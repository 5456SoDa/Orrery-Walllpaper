//! Integration test for the real WebView2 backend.
//!
//! Creates a wallpaper-like Win32 window, embeds a [`WebView2`] into it,
//! serves a local HTML page through the `wallpaper.local` virtual host, waits
//! for the navigation to complete and checks that the page's external
//! requests were intercepted by the sandbox instead of leaving the machine.
//!
//! It needs a desktop and the WebView2 runtime, so it is ignored by default:
//!
//! ```text
//! cargo test --test webview_attach -- --ignored
//! ```

use std::time::{Duration, Instant};

use orrery::engines::web::WebViewApi;
use orrery::engines::web::backend::WebView2;
use orrery::engines::web::engine::WALLPAPER_URL;
use orrery::engines::web::policy::Permissions;
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WM_QUIT, WNDCLASSW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

/// How long the test waits for one WebView2 event.
const TIMEOUT: Duration = Duration::from_secs(10);

const WINDOW_CLASS: PCWSTR = w!("OrreryWebviewAttachTest");

/// Local page: an external image, an external fetch and a popup that the
/// sandbox must intercept.
const HTML: &str = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Orrery WebView2 attach test</title></head>
<body>
<h1>Orrery WebView2 attach test</h1>
<img src="https://example.com/pixel.png" alt="">
<script>
  fetch('https://example.com/leak').catch(() => {});
  window.open('https://example.com/popup');
</script>
</body>
</html>
"#;

#[test]
#[ignore = "needs a desktop and the WebView2 runtime"]
fn attaches_to_a_wallpaper_window_and_blocks_network() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    std::fs::write(root.path().join("index.html"), HTML)?;
    let data = tempfile::tempdir()?;
    let hwnd = create_window()?;

    let mut backend =
        WebView2::with_data_directory(Permissions::default(), data.path().to_path_buf());
    backend.set_root(root.path())?;
    backend.create(hwnd.0 as isize)?;
    backend.navigate(WALLPAPER_URL)?;

    let deadline = Instant::now() + TIMEOUT;
    let navigated = pump_until(deadline, || backend.stats().navigations_completed > 0);
    let stats = backend.stats();
    assert!(
        navigated,
        "the local page did not finish loading within {TIMEOUT:?}: {stats:?}"
    );
    assert_eq!(
        stats.navigation_failures, 0,
        "the local page failed to load: {stats:?}"
    );
    assert_eq!(
        stats.navigations_blocked, 0,
        "the wallpaper's own page was blocked: {stats:?}"
    );

    let deadline = Instant::now() + TIMEOUT;
    let blocked = pump_until(deadline, || backend.stats().external_requests_blocked > 0);
    let stats = backend.stats();
    assert!(
        blocked,
        "no external request was intercepted within {TIMEOUT:?}: {stats:?}"
    );
    assert_eq!(
        stats.external_requests_allowed, 0,
        "an external request escaped the sandbox: {stats:?}"
    );

    // Rebinding the live web view to another folder must replace the mapping
    // and keep serving pages.
    let second = tempfile::tempdir()?;
    std::fs::write(
        second.path().join("index.html"),
        "<!doctype html><title>second</title>",
    )?;
    let completed_before = backend.stats().navigations_completed;
    backend.set_root(second.path())?;
    backend.navigate(&format!("{WALLPAPER_URL}?second=1"))?;
    let deadline = Instant::now() + TIMEOUT;
    assert!(
        pump_until(deadline, || backend.stats().navigations_completed
            > completed_before),
        "the navigation after rebinding did not complete: {:?}",
        backend.stats()
    );
    assert_eq!(backend.stats().navigation_failures, 0);

    // Hiding + suspending the live view and resuming it must work from the
    // same thread.
    backend.set_visible(false)?;
    backend.suspend()?;
    backend.resume()?;
    backend.set_visible(true)?;

    backend.close()?;
    // SAFETY: the window was created above and the web view is closed.
    unsafe { DestroyWindow(hwnd) }?;
    Ok(())
}

/// Register the test window class and create a visible 800x600 host window.
fn create_window() -> anyhow::Result<HWND> {
    // SAFETY: asking for this module's handle needs no preconditions.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: HINSTANCE(instance.0),
        lpszClassName: WINDOW_CLASS,
        ..Default::default()
    };
    // SAFETY: `class` is a fully initialized class description that lives
    // through the call.
    let atom = unsafe { RegisterClassW(&class) };
    if atom == 0 {
        // SAFETY: reading the thread's last error.
        let error = unsafe { GetLastError() };
        anyhow::ensure!(
            error == ERROR_CLASS_ALREADY_EXISTS,
            "registering the test window class failed: {error:?}"
        );
    }
    // SAFETY: the class is registered and every argument is a plain value.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            WINDOW_CLASS,
            w!("Orrery WebView2 attach test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            None,
            None,
            Some(HINSTANCE(instance.0)),
            None,
        )
    }?;
    Ok(hwnd)
}

/// # Safety
///
/// Standard window procedure contract: `hwnd` is a live window and the
/// remaining values come from the message being dispatched.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: see the function contract.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Dispatch every queued message, as the app's event loop does.
fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: standard Win32 message pump on the thread that owns the windows.
    unsafe {
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Pump messages until `condition` holds or `deadline` passes.
fn pump_until(deadline: Instant, mut condition: impl FnMut() -> bool) -> bool {
    while Instant::now() < deadline {
        pump_messages();
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    pump_messages();
    condition()
}
