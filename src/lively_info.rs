//! Tolerant import of Lively Wallpaper's `LivelyInfo.json`.
//!
//! A wallpaper folder written by Lively may carry a `LivelyInfo.json` with the
//! display title, description, thumbnail and wallpaper type. The file is
//! user-supplied metadata from different Lively versions, so parsing never
//! fails loudly: anything absent or malformed simply yields `None`.

use std::path::{Path, PathBuf};

use serde::Deserialize;

/// Metadata from a Lively wallpaper folder's `LivelyInfo.json`.
///
/// Every field is optional: Lively versions differ in what they write, and a
/// partial file is still useful.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LivelyInfo {
    /// Display title (`Title`).
    pub title: Option<String>,
    /// Longer description (`Desc`).
    pub description: Option<String>,
    /// Preview image (`Thumbnail`), resolved against the wallpaper folder.
    pub thumbnail: Option<PathBuf>,
    /// Lively's wallpaper type (`Type`), as text.
    pub wallpaper_type: Option<String>,
}

/// The JSON shape of `LivelyInfo.json`. Unknown keys are ignored and every
/// field is optional, so old and new Lively versions both parse.
#[derive(Deserialize)]
struct RawLivelyInfo {
    #[serde(rename = "Title")]
    title: Option<String>,
    #[serde(rename = "Desc")]
    description: Option<String>,
    #[serde(rename = "Thumbnail")]
    thumbnail: Option<String>,
    #[serde(rename = "Type")]
    wallpaper_type: Option<serde_json::Value>,
}

/// Read `LivelyInfo.json` from `dir`.
///
/// Returns `None` when the file is missing, unreadable, or not a valid
/// `LivelyInfo.json` object. Never panics: the file belongs to the user's
/// wallpaper collection.
pub fn parse_lively_info(dir: &Path) -> Option<LivelyInfo> {
    let bytes = std::fs::read(dir.join("LivelyInfo.json")).ok()?;
    let raw: RawLivelyInfo = serde_json::from_slice(&bytes).ok()?;
    Some(LivelyInfo {
        title: raw.title,
        description: raw.description,
        // The thumbnail comes from a user-supplied file: resolve it against
        // the wallpaper folder and reject anything that escapes or is missing.
        thumbnail: raw
            .thumbnail
            .and_then(|thumbnail| resolve_thumbnail(dir, &thumbnail)),
        wallpaper_type: raw.wallpaper_type.and_then(value_as_text),
    })
}

/// Resolve a `Thumbnail` value against the wallpaper folder.
///
/// The value may be absolute or contain `..`, so only a path that stays
/// inside `dir` (also after resolving symlinks) and names an existing file is
/// accepted. Anything else is dropped instead of letting the UI read an
/// arbitrary file from disk.
fn resolve_thumbnail(dir: &Path, thumbnail: &str) -> Option<PathBuf> {
    let candidate = normalize_lexically(&dir.join(thumbnail));
    if !candidate.starts_with(normalize_lexically(dir)) || !candidate.is_file() {
        return None;
    }
    // A symlink inside the folder must not point outside it either.
    let real = candidate.canonicalize().ok()?;
    let root = dir.canonicalize().ok()?;
    real.starts_with(root).then_some(candidate)
}

/// Resolve `.` and `..` components without touching the file system.
fn normalize_lexically(path: &Path) -> PathBuf {
    use std::path::Component;

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Lively writes `Type` as a number in some versions and as the enum name in
/// others; both become text. Non-scalar values are dropped.
fn value_as_text(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_info(dir: &Path, json: &str) {
        std::fs::write(dir.join("LivelyInfo.json"), json).unwrap();
    }

    #[test]
    fn parses_title_description_thumbnail_and_type() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("preview.jpg"), b"image").unwrap();
        write_info(
            dir.path(),
            r#"{
                "AppVersion": "1.7.4.0",
                "Title": "Aurora",
                "Desc": "Northern lights",
                "Thumbnail": "preview.jpg",
                "Type": "web",
                "Author": "someone"
            }"#,
        );

        let info = parse_lively_info(dir.path()).unwrap();

        assert_eq!(info.title.as_deref(), Some("Aurora"));
        assert_eq!(info.description.as_deref(), Some("Northern lights"));
        assert_eq!(info.thumbnail, Some(dir.path().join("preview.jpg")));
        assert_eq!(info.wallpaper_type.as_deref(), Some("web"));
    }

    #[test]
    fn thumbnail_must_stay_inside_the_wallpaper_folder() {
        let dir = tempfile::tempdir().unwrap();
        let wall = dir.path().join("wall");
        std::fs::create_dir(&wall).unwrap();
        std::fs::write(dir.path().join("outside.png"), b"image").unwrap();

        write_info(&wall, r#"{"Thumbnail": "../outside.png"}"#);
        assert_eq!(parse_lively_info(&wall).unwrap().thumbnail, None);

        let absolute = dir.path().join("outside.png");
        write_info(
            &wall,
            &format!(r#"{{"Thumbnail": {:?}}}"#, absolute.display().to_string()),
        );
        assert_eq!(parse_lively_info(&wall).unwrap().thumbnail, None);
    }

    #[test]
    fn thumbnail_must_exist() {
        let dir = tempfile::tempdir().unwrap();

        write_info(dir.path(), r#"{"Thumbnail": "missing.jpg"}"#);

        assert_eq!(parse_lively_info(dir.path()).unwrap().thumbnail, None);
    }

    #[test]
    fn numeric_type_is_kept_as_text() {
        let dir = tempfile::tempdir().unwrap();
        write_info(dir.path(), r#"{"Title": "Rain", "Type": 4}"#);

        let info = parse_lively_info(dir.path()).unwrap();

        assert_eq!(info.wallpaper_type.as_deref(), Some("4"));
    }

    #[test]
    fn corrupt_json_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        write_info(dir.path(), "{ not json");

        assert_eq!(parse_lively_info(dir.path()), None);
    }

    #[test]
    fn missing_file_returns_none() {
        let dir = tempfile::tempdir().unwrap();

        assert_eq!(parse_lively_info(dir.path()), None);
    }

    #[test]
    fn missing_fields_are_none() {
        let dir = tempfile::tempdir().unwrap();
        write_info(dir.path(), r#"{"Title": "Only a title"}"#);

        let info = parse_lively_info(dir.path()).unwrap();

        assert_eq!(info.title.as_deref(), Some("Only a title"));
        assert_eq!(info.description, None);
        assert_eq!(info.thumbnail, None);
        assert_eq!(info.wallpaper_type, None);
    }

    #[test]
    fn null_fields_are_none() {
        let dir = tempfile::tempdir().unwrap();
        write_info(
            dir.path(),
            r#"{"Title": null, "Thumbnail": null, "Type": null}"#,
        );

        let info = parse_lively_info(dir.path()).unwrap();

        assert_eq!(info, LivelyInfo::default());
    }

    #[test]
    fn json_that_is_not_an_object_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        write_info(dir.path(), "[1, 2, 3]");

        assert_eq!(parse_lively_info(dir.path()), None);
    }
}
