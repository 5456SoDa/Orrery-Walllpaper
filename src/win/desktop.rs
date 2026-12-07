//! Desktop integration: find the WorkerW window behind the desktop icons and
//! host one wallpaper window per monitor as its child.
//!
//! Explorer restarts and display changes tear the desktop windows down, so
//! callers forward the messages they receive to [`DesktopHost::handle_message`]
//! and the host rebuilds itself.

use std::mem::size_of;

use anyhow::{Context, anyhow};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, TRUE,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    MapWindowPoints,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, FindWindowW, GetClassNameW,
    GetParent, HWND_BOTTOM, MONITORINFOF_PRIMARY, RegisterClassW, SMTO_NORMAL, SW_SHOW,
    SWP_NOACTIVATE, SendMessageTimeoutW, SetWindowPos, ShowWindow, WM_DISPLAYCHANGE, WNDCLASSW,
    WS_CHILD, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_VISIBLE,
};
use windows::core::{BOOL, PCWSTR, w};

use super::system_state::Rect;

/// Undocumented shell message that asks `Progman` to spawn the `WorkerW`
/// window behind the desktop icons.
const SPAWN_WORKERW: u32 = 0x052C;

/// How long to wait for the shell to answer [`SPAWN_WORKERW`].
const SPAWN_WORKERW_TIMEOUT_MS: u32 = 1000;

/// Class name of the windows that host the wallpaper renderers.
const WALLPAPER_CLASS_NAME: &str = "OrreryWallpaper";

/// A window considered as the parent for the wallpaper windows.
///
/// The desktop is a tree of shell windows; [`choose_workerw`] picks the one
/// that sits behind the icons from a snapshot of this information.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// Window class of the candidate, e.g. `WorkerW`.
    pub hwnd_class: String,
    /// Window class of the candidate's parent, if it has one.
    pub parent_class: Option<String>,
    /// Whether the candidate has a `SHELLDLL_DefView` child (the desktop icons).
    pub has_defview_child: bool,
}

/// Pick the window that the wallpaper windows should be children of.
///
/// The WorkerW that owns the desktop icon view is the one behind the icons.
/// Returns an index into `candidates`, or `None` when no such WorkerW exists
/// (the caller then falls back to `Progman`).
pub fn choose_workerw(candidates: &[Candidate]) -> Option<usize> {
    candidates
        .iter()
        .position(|candidate| candidate.hwnd_class == "WorkerW" && candidate.has_defview_child)
}

/// One monitor and the wallpaper window hosted on it.
#[derive(Clone, Debug)]
pub struct MonitorInfo {
    /// Device name, e.g. `\\.\DISPLAY1`.
    pub device: String,
    /// Monitor rectangle in physical screen coordinates.
    pub rect: Rect,
    /// Whether this is the primary monitor.
    pub primary: bool,
    /// Wallpaper window covering this monitor.
    pub hwnd: HWND,
}

/// The desktop integration: a parent window behind the desktop icons and one
/// wallpaper child window per monitor.
pub struct DesktopHost {
    parent: HWND,
    monitors: Vec<MonitorInfo>,
}

/// Whether `msg` asks for the wallpaper windows to be rebuilt: a display
/// change, or the shell's `TaskbarCreated` broadcast after an Explorer
/// restart.
pub fn is_desktop_change(msg: u32, taskbar_created: u32) -> bool {
    msg == WM_DISPLAYCHANGE || (taskbar_created != 0 && msg == taskbar_created)
}

impl DesktopHost {
    /// Find the desktop and create one wallpaper window per monitor.
    pub fn attach() -> anyhow::Result<Self> {
        register_wallpaper_class()?;
        let parent = desktop_parent()?;
        let monitors = create_wallpaper_windows(parent)?;
        Ok(Self { parent, monitors })
    }

    /// The window the wallpaper windows are children of.
    pub fn parent(&self) -> HWND {
        self.parent
    }

    /// The wallpaper window of every monitor, in display enumeration order.
    pub fn monitors(&self) -> &[MonitorInfo] {
        &self.monitors
    }

    /// Destroy and recreate the wallpaper windows, e.g. after Explorer
    /// restarted or a display was plugged in.
    pub fn rebuild(&mut self) -> anyhow::Result<()> {
        self.destroy_windows();
        let parent = desktop_parent()?;
        let monitors = create_wallpaper_windows(parent)?;
        self.parent = parent;
        self.monitors = monitors;
        Ok(())
    }

    /// Rebuild when `msg` is a display change or the shell's own
    /// `TaskbarCreated` message (sent when Explorer restarts). Returns whether
    /// a rebuild happened.
    pub fn handle_message(&mut self, msg: u32, taskbar_created: u32) -> anyhow::Result<bool> {
        if !is_desktop_change(msg, taskbar_created) {
            return Ok(false);
        }
        self.rebuild()?;
        Ok(true)
    }

    /// Destroy the wallpaper windows, keeping the host usable for a rebuild.
    fn destroy_windows(&mut self) {
        for monitor in self.monitors.drain(..) {
            // Explorer destroys the windows together with their parent, and
            // the handle may already belong to an unrelated window, so only
            // destroy windows that are still ours.
            if class_name(monitor.hwnd) == WALLPAPER_CLASS_NAME {
                let _ = unsafe { DestroyWindow(monitor.hwnd) };
            }
        }
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        self.destroy_windows();
    }
}

#[cfg(test)]
impl DesktopHost {
    /// A host over `monitors` with no real windows, for tests of code that
    /// only needs the monitor list.
    pub(crate) fn for_test(monitors: Vec<MonitorInfo>) -> Self {
        Self {
            parent: HWND(std::ptr::null_mut()),
            monitors,
        }
    }
}

/// The window behind the desktop icons: the `WorkerW` that owns the icon view,
/// or `Progman` when the shell has no such `WorkerW`.
fn desktop_parent() -> anyhow::Result<HWND> {
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null()) }
        .context("finding the desktop (Progman) window")?;
    // Ask the shell to create the WorkerW window behind the icons. This is
    // best effort: the window may already exist and the shell may ignore it.
    unsafe {
        let _ = SendMessageTimeoutW(
            progman,
            SPAWN_WORKERW,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            SPAWN_WORKERW_TIMEOUT_MS,
            None,
        );
    }
    Ok(workerw_behind_icons().unwrap_or(progman))
}

/// Find the top-level `WorkerW` that hosts the desktop icon view.
fn workerw_behind_icons() -> Option<HWND> {
    let mut windows = Vec::new();
    let mut candidates = Vec::new();
    let mut after = None;
    while let Ok(hwnd) = unsafe { FindWindowExW(None, after, w!("WorkerW"), PCWSTR::null()) } {
        candidates.push(Candidate {
            hwnd_class: class_name(hwnd),
            parent_class: parent_class(hwnd),
            has_defview_child: unsafe {
                FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), PCWSTR::null())
            }
            .is_ok(),
        });
        windows.push(hwnd);
        after = Some(hwnd);
    }
    choose_workerw(&candidates).map(|index| windows[index])
}

/// The window class name of a window, e.g. `WorkerW`.
fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    let length = (length.max(0) as usize).min(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
}

/// The class name of a window's parent, if it has one.
fn parent_class(hwnd: HWND) -> Option<String> {
    unsafe { GetParent(hwnd) }.ok().map(class_name)
}

/// Register the wallpaper window class (idempotent within a process).
fn register_wallpaper_class() -> anyhow::Result<()> {
    let instance = module_instance()?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(wallpaper_proc),
        hInstance: instance,
        lpszClassName: w!("OrreryWallpaper"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = unsafe { GetLastError() };
        if error != ERROR_CLASS_ALREADY_EXISTS {
            return Err(anyhow!(
                "registering the wallpaper window class failed: {error:?}"
            ));
        }
    }
    Ok(())
}

/// Window procedure of the wallpaper windows. Default handling is enough:
/// the windows only exist to be drawn into by a renderer.
unsafe extern "system" fn wallpaper_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// This process's module instance handle.
fn module_instance() -> anyhow::Result<HINSTANCE> {
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .context("reading this module's instance handle")?;
    Ok(HINSTANCE(module.0))
}

/// A monitor that should get a wallpaper window.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorTarget {
    pub device: String,
    pub rect: Rect,
    pub primary: bool,
}

/// Every monitor currently attached, without creating any windows.
pub fn attached_monitors() -> Vec<MonitorTarget> {
    enumerate_monitors()
}

/// Whether the `WorkerW` window behind the desktop icons exists.
///
/// Windows 11 shells often have no such `WorkerW`: the wallpaper is then
/// hosted by `Progman` instead, which works just as well.
pub fn workerw_found() -> bool {
    workerw_behind_icons().is_some()
}

/// Create one wallpaper window per monitor, as children of `parent`.
///
/// On failure, the windows created so far are destroyed before returning.
fn create_wallpaper_windows(parent: HWND) -> anyhow::Result<Vec<MonitorInfo>> {
    let targets = enumerate_monitors();
    if targets.is_empty() {
        return Err(anyhow!("no monitors were found"));
    }
    let instance = module_instance()?;
    let mut monitors = Vec::new();
    for target in targets {
        match create_wallpaper_window(parent, &target, instance) {
            Ok(hwnd) => monitors.push(MonitorInfo {
                device: target.device,
                rect: target.rect,
                primary: target.primary,
                hwnd,
            }),
            Err(error) => {
                for monitor in monitors {
                    let _ = unsafe { DestroyWindow(monitor.hwnd) };
                }
                return Err(
                    error.context(format!("creating a wallpaper window on {}", target.device))
                );
            }
        }
    }
    Ok(monitors)
}

/// Create, parent and show the wallpaper window for one monitor.
fn create_wallpaper_window(
    parent: HWND,
    target: &MonitorTarget,
    instance: HINSTANCE,
) -> anyhow::Result<HWND> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("OrreryWallpaper"),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
    }
    .context("creating the wallpaper window")?;

    let placed = (|| -> anyhow::Result<()> {
        place_on_monitor(hwnd, &target.rect, parent)?;
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        Ok(())
    })();

    if let Err(error) = placed {
        let _ = unsafe { DestroyWindow(hwnd) };
        return Err(error);
    }
    Ok(hwnd)
}

/// Move a wallpaper window over its monitor.
///
/// Child coordinates are relative to the parent's client area, so the monitor
/// rectangle is mapped from screen coordinates first.
fn place_on_monitor(hwnd: HWND, rect: &Rect, parent: HWND) -> anyhow::Result<()> {
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    unsafe { MapWindowPoints(None, Some(parent), &mut corners) };
    let width = corners[1].x - corners[0].x;
    let height = corners[1].y - corners[0].y;
    // Keep the wallpaper at the bottom of the parent's children so the icon
    // view stays above it.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_BOTTOM),
            corners[0].x,
            corners[0].y,
            width,
            height,
            SWP_NOACTIVATE,
        )
    }
    .context("positioning the wallpaper window over its monitor")
}

/// Every monitor currently attached to the desktop.
fn enumerate_monitors() -> Vec<MonitorTarget> {
    let mut monitors = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor),
            LPARAM(&mut monitors as *mut Vec<MonitorTarget> as isize),
        );
    }
    monitors
}

/// Collect one monitor target per monitor.
///
/// # Safety
///
/// `data` must point to a live `Vec<MonitorTarget>` for the whole duration of
/// the enumeration; [`enumerate_monitors`] guarantees that.
unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: see the function contract.
    let monitors = unsafe { &mut *(data.0 as *mut Vec<MonitorTarget>) };
    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info.monitorInfo) }.as_bool() {
        monitors.push(MonitorTarget {
            device: String::from_utf16_lossy(&info.szDevice[..wide_len(&info.szDevice)]),
            rect: Rect::from(info.monitorInfo.rcMonitor),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    TRUE
}

/// Length of a NUL-terminated wide string.
fn wide_len(buffer: &[u16]) -> usize {
    buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(class: &str, parent: Option<&str>, has_defview_child: bool) -> Candidate {
        Candidate {
            hwnd_class: class.into(),
            parent_class: parent.map(Into::into),
            has_defview_child,
        }
    }

    #[test]
    fn no_candidates_chooses_nothing() {
        assert_eq!(choose_workerw(&[]), None);
    }

    #[test]
    fn chooses_the_workerw_with_a_defview_child() {
        let candidates = [candidate("WorkerW", None, true)];
        assert_eq!(choose_workerw(&candidates), Some(0));
    }

    #[test]
    fn chooses_the_only_workerw_with_a_defview_child_among_many() {
        let candidates = [
            candidate("WorkerW", None, false),
            candidate("WorkerW", Some("Progman"), true),
            candidate("WorkerW", None, false),
        ];
        assert_eq!(choose_workerw(&candidates), Some(1));
    }

    #[test]
    fn no_defview_child_chooses_nothing() {
        let candidates = [
            candidate("WorkerW", None, false),
            candidate("WorkerW", Some("Progman"), false),
        ];
        assert_eq!(choose_workerw(&candidates), None);
    }

    #[test]
    fn ignores_non_workerw_windows_even_with_a_defview_child() {
        let candidates = [
            candidate("Progman", None, true),
            candidate("WorkerW", None, true),
        ];
        assert_eq!(choose_workerw(&candidates), Some(1));
    }

    #[test]
    fn desktop_changes_are_display_changes_and_shell_restarts() {
        assert!(is_desktop_change(WM_DISPLAYCHANGE, 0));
        assert!(is_desktop_change(0xC123, 0xC123));
        // An unrelated message, or a zero taskbar id, is not a rebuild.
        assert!(!is_desktop_change(0xC124, 0xC123));
        assert!(!is_desktop_change(0, 0));
    }
}
