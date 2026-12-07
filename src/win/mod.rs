//! Windows-specific code: Win32 bindings, the desktop integration layer, the
//! tray icon and autostart registration.

pub mod autostart;
pub mod desktop;
pub mod dpi;
pub mod system_state;
pub mod tray;

pub use autostart::{autostart_command, is_autostart_enabled, set_autostart};
pub use desktop::{Candidate, DesktopHost, MonitorInfo, choose_workerw};
pub use dpi::set_process_dpi_awareness;
pub use system_state::{Rect, WindowInfo, is_fullscreen, read_system_state};
pub use tray::{TrayAction, TrayHandle, spawn_tray};
