use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What kind of wallpaper a library entry points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperKind {
    Video,
    Web,
}

/// Where a wallpaper came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WallpaperOrigin {
    Local,
    Downloaded {
        source: String,
        url: String,
        license: String,
    },
}

/// Metadata for one wallpaper in the library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallpaperEntry {
    pub id: String,
    pub title: String,
    pub kind: WallpaperKind,
    pub path: PathBuf,
    pub thumbnail: Option<PathBuf>,
    pub origin: WallpaperOrigin,
    pub sha256: Option<String>,
}

/// The persisted wallpaper library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub walls: Vec<WallpaperEntry>,
}

/// File extensions that identify a video wallpaper.
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "gif"];

impl Library {
    /// Load the library from `path`, falling back to an empty library when the
    /// file is missing. A corrupt file is renamed to `<file>.bak` first so its
    /// bytes are never lost.
    pub fn load_from(path: &Path) -> Library {
        let Ok(bytes) = std::fs::read(path) else {
            return Library::default();
        };
        match serde_json::from_slice(&bytes) {
            Ok(library) => library,
            Err(_) => {
                crate::config::backup_corrupt_file(path);
                Library::default()
            }
        }
    }

    /// Persist the library to `path`, replacing the file atomically.
    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        crate::config::atomic_write(path, &bytes)
    }

    /// Detect what kind of wallpaper `path` is: a video file by extension, or a
    /// web wallpaper when it is a folder containing `index.html`.
    pub fn detect_kind(path: &Path) -> Option<WallpaperKind> {
        if path.is_dir() {
            return path
                .join("index.html")
                .is_file()
                .then_some(WallpaperKind::Web);
        }
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        VIDEO_EXTENSIONS
            .contains(&ext.as_str())
            .then_some(WallpaperKind::Video)
    }

    /// Add the wallpaper at `path` and return its entry id. The path is stored
    /// canonically, so adding the same wallpaper twice returns the existing id
    /// instead of creating a duplicate entry.
    ///
    /// Web wallpapers (a folder with `index.html`) import their title and
    /// thumbnail from the folder's `LivelyInfo.json` when it has one.
    pub fn add(&mut self, path: &Path) -> anyhow::Result<String> {
        let Some(kind) = Self::detect_kind(path) else {
            anyhow::bail!("not a supported wallpaper: {}", path.display());
        };
        let path = path.canonicalize()?;
        if let Some(existing) = self.walls.iter().find(|wall| wall.path == path) {
            return Ok(existing.id.clone());
        }
        let info = if kind == WallpaperKind::Web {
            crate::lively_info::parse_lively_info(&path)
        } else {
            None
        };
        let title = info
            .as_ref()
            .and_then(|info| info.title.as_deref())
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| display_title(&path));
        let id = Uuid::new_v4().to_string();
        self.walls.push(WallpaperEntry {
            id: id.clone(),
            title,
            kind,
            path,
            thumbnail: info.and_then(|info| info.thumbnail),
            origin: WallpaperOrigin::Local,
            sha256: None,
        });
        Ok(id)
    }

    /// Look up an entry by id.
    pub fn get(&self, id: &str) -> Option<&WallpaperEntry> {
        self.walls.iter().find(|wall| wall.id == id)
    }

    /// Remove the entry with `id`, returning whether it existed.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.walls.len();
        self.walls.retain(|wall| wall.id != id);
        self.walls.len() != before
    }
}

/// Human-readable title for `path`: the file stem for files (`clip.mp4` ->
/// `clip`) and the folder name for directories.
fn display_title(path: &Path) -> String {
    let name = if path.is_dir() {
        path.file_name()
    } else {
        path.file_stem()
    };
    name.map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_video_by_extension_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("clip.MP4");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(Library::detect_kind(&f), Some(WallpaperKind::Video));
    }

    #[test]
    fn detects_web_folder_with_index_html() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<html></html>").unwrap();
        assert_eq!(Library::detect_kind(dir.path()), Some(WallpaperKind::Web));
    }

    #[test]
    fn folder_without_index_html_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Library::detect_kind(dir.path()), None);
    }

    #[test]
    fn unknown_extension_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("notes.txt");
        std::fs::write(&f, b"x").unwrap();
        assert_eq!(Library::detect_kind(&f), None);
    }

    #[test]
    fn add_video_file_returns_id_and_entry() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("sunset.mp4");
        std::fs::write(&f, b"x").unwrap();
        let mut lib = Library::default();
        let id = lib.add(&f).unwrap();
        let entry = lib.get(&id).unwrap();
        assert_eq!(entry.kind, WallpaperKind::Video);
        assert_eq!(entry.title, "sunset");
    }

    #[test]
    fn adding_same_path_twice_returns_same_id() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("sunset.mp4");
        std::fs::write(&f, b"x").unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let mut lib = Library::default();
        let first = lib.add(&f).unwrap();
        // Same file, different spelling of the path: dedupe by canonical path.
        let second = lib.add(&sub.join("..").join("sunset.mp4")).unwrap();
        assert_eq!(first, second);
        assert_eq!(lib.walls.len(), 1);
    }

    #[test]
    fn remove_deletes_entry() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("sunset.mp4");
        std::fs::write(&f, b"x").unwrap();
        let mut lib = Library::default();
        let id = lib.add(&f).unwrap();
        assert!(lib.remove(&id));
        assert!(lib.get(&id).is_none());
        assert!(!lib.remove(&id));
    }

    #[test]
    fn add_unknown_path_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("notes.txt");
        std::fs::write(&f, b"x").unwrap();
        let mut lib = Library::default();
        assert!(lib.add(&f).is_err());
        assert!(lib.walls.is_empty());
    }

    #[test]
    fn add_web_folder_imports_lively_title_and_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Aurora Sky");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("index.html"), "<html></html>").unwrap();
        std::fs::write(folder.join("preview.jpg"), b"image").unwrap();
        std::fs::write(
            folder.join("LivelyInfo.json"),
            r#"{"Title": "Aurora", "Thumbnail": "preview.jpg"}"#,
        )
        .unwrap();
        let mut lib = Library::default();

        let id = lib.add(&folder).unwrap();
        let entry = lib.get(&id).unwrap();

        assert_eq!(entry.kind, WallpaperKind::Web);
        assert_eq!(entry.title, "Aurora");
        let folder = folder.canonicalize().unwrap();
        assert_eq!(entry.thumbnail, Some(folder.join("preview.jpg")));
    }

    #[test]
    fn add_web_folder_without_lively_info_uses_folder_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Aurora Sky");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("index.html"), "<html></html>").unwrap();
        let mut lib = Library::default();

        let id = lib.add(&folder).unwrap();
        let entry = lib.get(&id).unwrap();

        assert_eq!(entry.kind, WallpaperKind::Web);
        assert_eq!(entry.title, "Aurora Sky");
        assert_eq!(entry.thumbnail, None);
    }

    #[test]
    fn an_empty_lively_title_falls_back_to_the_folder_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Aurora Sky");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("index.html"), "<html></html>").unwrap();
        std::fs::write(folder.join("LivelyInfo.json"), r#"{"Title": "   "}"#).unwrap();
        let mut lib = Library::default();

        let id = lib.add(&folder).unwrap();

        assert_eq!(lib.get(&id).unwrap().title, "Aurora Sky");
    }

    #[test]
    fn save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("sunset.mp4");
        std::fs::write(&video, b"x").unwrap();

        let mut lib = Library::default();
        lib.add(&video).unwrap();
        let path = dir.path().join("library.json");
        lib.save_to(&path).unwrap();

        assert_eq!(Library::load_from(&path), lib);
        assert!(!dir.path().join("library.json.tmp").exists());
    }

    #[test]
    fn unicode_path_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let thai_dir = dir.path().join("วอลเปเปอร์");
        std::fs::create_dir(&thai_dir).unwrap();
        let video = thai_dir.join("พระอาทิตย์.mp4");
        std::fs::write(&video, b"x").unwrap();

        let mut lib = Library::default();
        lib.add(&video).unwrap();
        let path = thai_dir.join("library.json");
        lib.save_to(&path).unwrap();

        assert_eq!(Library::load_from(&path), lib);
    }

    #[test]
    fn missing_library_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            Library::load_from(&dir.path().join("library.json")),
            Library::default()
        );
    }

    #[test]
    fn corrupt_library_is_backed_up_and_default_returned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Library::load_from(&path), Library::default());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("library.json.bak")).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn downloaded_origin_roundtrips_through_json() {
        let mut lib = Library::default();
        lib.walls.push(WallpaperEntry {
            id: "abc".into(),
            title: "Rain".into(),
            kind: WallpaperKind::Web,
            path: PathBuf::from("rain"),
            thumbnail: Some(PathBuf::from("rain.png")),
            origin: WallpaperOrigin::Downloaded {
                source: "Orrery catalog".into(),
                url: "https://example.com/rain".into(),
                license: "CC0".into(),
            },
            sha256: Some("deadbeef".into()),
        });
        let json = serde_json::to_string(&lib).unwrap();
        assert_eq!(serde_json::from_str::<Library>(&json).unwrap(), lib);
    }
}
