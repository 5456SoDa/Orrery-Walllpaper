//! Integration test for embedding wallpaper windows behind the desktop icons.
//!
//! Needs an interactive desktop session, so it is ignored by default:
//! `cargo test --test desktop_attach -- --ignored`

use orrery::win::desktop::DesktopHost;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetParent, GetSystemMetrics, IsWindow, SM_CMONITORS,
};

#[test]
#[ignore = "requires an interactive desktop session"]
fn attaches_one_wallpaper_window_per_monitor_behind_the_desktop() {
    let host = DesktopHost::attach().expect("attaching to the desktop");

    let expected_parent = host.parent();
    let monitor_count = unsafe { GetSystemMetrics(SM_CMONITORS) } as usize;
    assert_eq!(
        host.monitors().len(),
        monitor_count,
        "one wallpaper window per monitor"
    );

    for monitor in host.monitors() {
        assert!(
            unsafe { IsWindow(Some(monitor.hwnd)) }.as_bool(),
            "wallpaper window on {} must exist",
            monitor.device
        );
        assert_eq!(
            unsafe { GetParent(monitor.hwnd) }.ok(),
            Some(expected_parent),
            "wallpaper window on {} must be a child of the desktop host",
            monitor.device
        );
    }

    for monitor in host.monitors() {
        let _ = unsafe { DestroyWindow(monitor.hwnd) };
    }
}
