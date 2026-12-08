//! Wallpaper playback engines: the backend trait and the per-monitor manager
//! that owns one engine per display.

pub mod factory;
pub mod manager;
pub mod mpv;
pub mod mpv_api;
pub mod web;

use crate::library::WallpaperEntry;

pub use factory::{EngineKind, engine_kind_for};
pub use manager::{Assignment, EngineManager};
pub use mpv::{LibMpv, MpvEngine, check_dll, dll_path};
pub use mpv_api::MpvApi;

/// Lifecycle state of a playback engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EngineState {
    /// No wallpaper is loaded.
    #[default]
    Idle,
    /// A wallpaper is loaded and playing.
    Playing,
    /// A wallpaper is loaded but paused.
    Paused,
}

/// A wallpaper playback backend (mpv, web, ...) driving one monitor.
pub trait Engine {
    /// Load `wallpaper` and start playing it, replacing whatever was loaded.
    fn load(&mut self, wallpaper: &WallpaperEntry) -> anyhow::Result<()>;

    /// Pause playback, keeping the wallpaper loaded.
    fn pause(&mut self) -> anyhow::Result<()>;

    /// Resume playback of the loaded wallpaper.
    fn resume(&mut self) -> anyhow::Result<()>;

    /// Stop playback and unload the wallpaper.
    fn stop(&mut self) -> anyhow::Result<()>;

    /// Set the playback volume, 0-100.
    fn set_volume(&mut self, volume: u8) -> anyhow::Result<()>;

    /// Current lifecycle state.
    fn state(&self) -> EngineState;
}
