//! Windows-specific code: Win32 bindings and the desktop integration layer.

pub mod desktop;
pub mod system_state;

pub use desktop::{Candidate, DesktopHost, MonitorInfo, choose_workerw};
pub use system_state::{Rect, WindowInfo, is_fullscreen, read_system_state};
