//! System state read from Win32: the foreground window, fullscreen detection,
//! power source and remote-desktop session.

use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetForegroundWindow, GetSystemMetrics, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, SM_CXSCREEN, SM_CYSCREEN, SM_REMOTESESSION,
    WS_EX_NOACTIVATE,
};
use windows::core::{BOOL, PWSTR};

use crate::rules::SystemState;

/// How many pixels a window may fall short of a monitor edge and still count
/// as covering it.
const FULLSCREEN_TOLERANCE: i32 = 1;

/// Executables that never count as fullscreen: the shell and this app itself.
const EXCLUDED_PROCESSES: [&str; 2] = ["explorer.exe", "orrery.exe"];

/// `SYSTEM_POWER_STATUS::ACLineStatus` when running on battery
/// (`AC_LINE_OFFLINE`, which lives in a module we do not otherwise bind).
const AC_LINE_OFFLINE: u8 = 0;

/// A screen rectangle in physical pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// Whether `self` covers all of `other`, with `tolerance` pixels of slack
    /// allowed on every side.
    fn covers(&self, other: &Rect, tolerance: i32) -> bool {
        self.left <= other.left + tolerance
            && self.top <= other.top + tolerance
            && self.right >= other.right - tolerance
            && self.bottom >= other.bottom - tolerance
    }

    /// The overlapping area with `other`, in square pixels.
    fn intersection_area(&self, other: &Rect) -> i64 {
        let width =
            (i64::from(self.right.min(other.right)) - i64::from(self.left.max(other.left))).max(0);
        let height =
            (i64::from(self.bottom.min(other.bottom)) - i64::from(self.top.max(other.top))).max(0);
        width * height
    }
}

impl From<RECT> for Rect {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

/// Everything known about the foreground window.
#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub rect: Rect,
    pub monitor_rect: Rect,
    pub visible: bool,
    pub style: u32,
    pub ex_style: u32,
    pub process: Option<String>,
}

/// Read the current system state.
pub fn read_system_state() -> SystemState {
    let foreground = foreground_window();
    SystemState {
        fullscreen: foreground.as_ref().is_some_and(is_fullscreen),
        on_battery: on_battery(),
        remote_desktop: remote_desktop(),
        foreground_process: foreground.and_then(|window| window.process),
    }
}

/// Whether a window is fullscreen and should pause wallpaper playback.
///
/// A window counts as fullscreen when it is visible, its rectangle covers the
/// whole monitor (within [`FULLSCREEN_TOLERANCE`]), it does not belong to the
/// shell or to Orrery itself, and it is not an [`WS_EX_NOACTIVATE`] window.
pub fn is_fullscreen(window: &WindowInfo) -> bool {
    window.visible
        && window.ex_style & WS_EX_NOACTIVATE.0 == 0
        && window
            .rect
            .covers(&window.monitor_rect, FULLSCREEN_TOLERANCE)
        && window
            .process
            .as_deref()
            .is_none_or(|process| !is_excluded_process(process))
}

/// Whether `process` is one of [`EXCLUDED_PROCESSES`], ignoring case and any
/// directory part.
fn is_excluded_process(process: &str) -> bool {
    let name = process.rsplit(['\\', '/']).next().unwrap_or(process);
    EXCLUDED_PROCESSES
        .iter()
        .any(|excluded| name.eq_ignore_ascii_case(excluded))
}

/// Describe the current foreground window, if there is one.
fn foreground_window() -> Option<WindowInfo> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let rect = Rect::from(rect);
        Some(WindowInfo {
            rect,
            monitor_rect: monitor_rect_for(rect),
            visible: IsWindowVisible(hwnd).as_bool(),
            style: GetWindowLongW(hwnd, GWL_STYLE) as u32,
            ex_style: GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
            process: process_name(hwnd),
        })
    }
}

/// The rectangle of the monitor a window is on, chosen as the monitor that
/// overlaps it the most.
fn monitor_rect_for(window_rect: Rect) -> Rect {
    let monitors = enumerate_monitors();
    monitors
        .iter()
        .copied()
        .filter(|monitor| monitor.intersection_area(&window_rect) > 0)
        .max_by_key(|monitor| monitor.intersection_area(&window_rect))
        .or_else(|| monitors.first().copied())
        .unwrap_or_else(primary_monitor_rect)
}

/// Rectangles of all monitors, in physical pixels.
fn enumerate_monitors() -> Vec<Rect> {
    let mut monitors: Vec<Rect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor),
            LPARAM(&mut monitors as *mut Vec<Rect> as isize),
        );
    }
    monitors
}

/// Collect one monitor rectangle per monitor.
///
/// # Safety
///
/// `data` must point to a live `Vec<Rect>` for the whole duration of the
/// enumeration; [`enumerate_monitors`] guarantees that.
unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: see the function contract.
    let monitors = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        monitors.push(Rect::from(info.rcMonitor));
    }
    TRUE
}

/// Fallback when monitor enumeration fails: the primary monitor always starts
/// at the origin.
fn primary_monitor_rect() -> Rect {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    Rect {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    }
}

/// The executable name of the process owning a window, e.g. `game.exe`.
fn process_name(hwnd: HWND) -> Option<String> {
    let mut process_id = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process_id));
    }
    if process_id == 0 {
        return None;
    }

    let process =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) }.ok()?;
    // Larger than MAX_PATH so long executable paths still fit.
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result.ok()?;

    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    path.rsplit(['\\', '/']).next().map(str::to_owned)
}

/// Whether the machine is running on battery. An unreadable power status is
/// treated as plugged in so wallpaper playback is not paused by mistake.
fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    let known = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
    known && status.ACLineStatus == AC_LINE_OFFLINE
}

/// Whether this is a Remote Desktop session.
fn remote_desktop() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WS_CAPTION, WS_THICKFRAME};

    const MONITOR: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    fn window(rect: Rect, process: Option<&str>) -> WindowInfo {
        WindowInfo {
            rect,
            monitor_rect: MONITOR,
            visible: true,
            style: 0,
            ex_style: 0,
            process: process.map(str::to_owned),
        }
    }

    #[test]
    fn borderless_fullscreen_window_is_fullscreen() {
        assert!(is_fullscreen(&window(MONITOR, Some("game.exe"))));
    }

    #[test]
    fn fullscreen_window_on_secondary_monitor_is_fullscreen() {
        let monitor = Rect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let info = WindowInfo {
            monitor_rect: monitor,
            ..window(monitor, Some("game.exe"))
        };
        assert!(is_fullscreen(&info));
    }

    #[test]
    fn maximized_window_with_caption_is_not_fullscreen() {
        // A maximized window overhangs the monitor border but stops at the
        // taskbar, so it never covers the whole monitor.
        let maximized = Rect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1048,
        };
        let info = WindowInfo {
            style: (WS_CAPTION | WS_THICKFRAME).0,
            ..window(maximized, Some("browser.exe"))
        };
        assert!(!is_fullscreen(&info));
    }

    #[test]
    fn explorer_fullscreen_is_not_fullscreen() {
        assert!(!is_fullscreen(&window(MONITOR, Some("explorer.exe"))));
    }

    #[test]
    fn own_process_fullscreen_is_not_fullscreen() {
        assert!(!is_fullscreen(&window(MONITOR, Some("Orrery.EXE"))));
    }

    #[test]
    fn missing_two_pixels_on_the_right_is_not_fullscreen() {
        let rect = Rect {
            right: MONITOR.right - 2,
            ..MONITOR
        };
        assert!(!is_fullscreen(&window(rect, Some("game.exe"))));
    }

    #[test]
    fn missing_one_pixel_on_the_right_is_fullscreen() {
        let rect = Rect {
            right: MONITOR.right - 1,
            ..MONITOR
        };
        assert!(is_fullscreen(&window(rect, Some("game.exe"))));
    }

    #[test]
    fn invisible_window_is_not_fullscreen() {
        let info = WindowInfo {
            visible: false,
            ..window(MONITOR, Some("game.exe"))
        };
        assert!(!is_fullscreen(&info));
    }

    #[test]
    fn noactivate_window_is_not_fullscreen() {
        let info = WindowInfo {
            ex_style: WS_EX_NOACTIVATE.0,
            ..window(MONITOR, Some("game.exe"))
        };
        assert!(!is_fullscreen(&info));
    }

    #[test]
    fn unknown_process_still_counts_as_fullscreen() {
        assert!(is_fullscreen(&window(MONITOR, None)));
    }
}
