//! Choosing the playback engine for a wallpaper.

use crate::library::WallpaperKind;

/// The playback engine a wallpaper needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// The mpv video engine.
    Mpv,
    /// The WebView2 web engine.
    Web,
}

/// The engine that can play `kind`.
pub fn engine_kind_for(kind: &WallpaperKind) -> EngineKind {
    match kind {
        WallpaperKind::Video => EngineKind::Mpv,
        WallpaperKind::Web => EngineKind::Web,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_wallpapers_use_the_mpv_engine() {
        assert_eq!(engine_kind_for(&WallpaperKind::Video), EngineKind::Mpv);
    }

    #[test]
    fn web_wallpapers_use_the_web_engine() {
        assert_eq!(engine_kind_for(&WallpaperKind::Web), EngineKind::Web);
    }
}
