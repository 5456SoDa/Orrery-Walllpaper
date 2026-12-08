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
        // A relative thumbnail is relative to the wallpaper folder; an
        // absolute one replaces the base in `Path::join`.
        thumbnail: raw.thumbnail.map(|thumbnail| dir.join(thumbnail)),
        wallpaper_type: raw.wallpaper_type.and_then(value_as_text),
    })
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
