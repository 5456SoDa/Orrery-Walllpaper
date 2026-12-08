//! Integration test for the real WebView2 backend.
//!
//! Creates a wallpaper-like Win32 window, embeds a [`WebView2`] into it,
//! serves a local HTML page through the `wallpaper.local` virtual host, waits
//! for the navigation to complete and checks that the page's external
//! requests - including ones from a cross-origin iframe and a shared worker -
//! were intercepted or cancelled by the sandbox instead of leaving the
//! machine.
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

/// Local page: an external image, an external fetch, a WebSocket, a WebRTC
/// peer connection, a cross-origin iframe and a shared worker - everything the
/// sandbox must intercept. The page writes its own findings into
/// `document.title`, which the backend reports back through `last_title`.
const HTML: &str = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Orrery WebView2 attach test</title></head>
<body>
<h1>Orrery WebView2 attach test</h1>
<img src="https://example.com/pixel.png" alt="">
<iframe src="https://example.com/frame.html" hidden></iframe>
<script>
  const report = [];
  const note = (text) => {
    report.push(text);
    document.title = report.join('|');
  };
  const nonce = Math.random().toString(36).slice(2);
  fetch('https://example.com/leak?' + nonce)
    .then((response) => note('fetch-resolved:' + response.status))
    .catch((error) => note('fetch-rejected:' + error.name));
  try {
    new WebSocket('wss://example.com/socket');
    note('ws-opened');
  } catch (error) {
    note('ws-threw:' + error.name);
  }
  try {
    new (WebSocket.prototype.constructor)('wss://example.com/bypass');
    note('ws-bypass-opened');
  } catch (error) {
    note('ws-bypass-threw:' + error.name);
  }
  try {
    new RTCPeerConnection();
    note('rtc-opened');
  } catch (error) {
    note('rtc-threw:' + error.name);
  }
  try {
    new (RTCPeerConnection.prototype.constructor)();
    note('rtc-bypass-opened');
  } catch (error) {
    note('rtc-bypass-threw:' + error.name);
  }
  // A shared worker is a scope where the document guard script never runs:
  // its external fetch must still reach the network handler and be blocked.
  try {
    const shared = new SharedWorker('shared.js');
    shared.port.onmessage = (event) => note('shared:' + event.data);
    shared.port.postMessage('fetch');
  } catch (error) {
    note('shared-threw:' + error.name);
  }
</script>
</body>
</html>
"#;

/// Shared worker script: runs in a worker scope, outside the document guard.
const SHARED_WORKER: &str = r#"onconnect = (event) => {
  const port = event.ports[0];
  port.onmessage = () => {
    fetch('https://example.com/shared-worker-leak')
      .then((response) => port.postMessage('resolved:' + response.status))
      .catch((error) => port.postMessage('rejected:' + error.name));
  };
};
"#;

#[test]
#[ignore = "needs a desktop and the WebView2 runtime"]
fn attaches_to_a_wallpaper_window_and_blocks_network() -> anyhow::Result<()> {
    let root = tempfile::tempdir()?;
    std::fs::write(root.path().join("index.html"), HTML)?;
    std::fs::write(root.path().join("shared.js"), SHARED_WORKER)?;
    let data = tempfile::tempdir()?;
    // The host is a plain top-level window rather than the app's
    // `OrreryWallpaper` child window: WebView2 only needs a valid HWND, and
    // the desktop-attach test covers the real parent separately.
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
    // `navigations_blocked` is not asserted to be zero here: the page's
    // cross-origin iframe is expected to be cancelled (checked below). The
    // completed navigation above proves the wallpaper's own page loaded.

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

    // The page itself must observe the sandbox: the APIs that bypass
    // WebView2's resource loader throw instead of connecting, and the blocked
    // responses still reach the page. The HTTP status is not readable from the
    // page: a synthetic WebView2 response does not pass the CORS check (tried
    // with `*` and the exact origin, and with 200 as well as 403), and a
    // no-cors response is opaque. That a request was intercepted - not silently
    // dropped or sent - is asserted below from the handler's own URI record.
    let deadline = Instant::now() + TIMEOUT;
    let reported = pump_until(deadline, || {
        backend
            .last_title()
            .is_some_and(|title| title.contains("fetch-"))
    });
    let title = backend.last_title().unwrap_or_default();
    assert!(
        reported,
        "the page never observed the blocked requests (title {title:?}, requests {:?})",
        backend.requested_uris()
    );
    assert!(
        title.contains("ws-threw:SecurityError"),
        "WebSocket was not blocked: {title:?}"
    );
    assert!(
        title.contains("ws-bypass-threw:SecurityError"),
        "WebSocket was reachable through its prototype's constructor: {title:?}"
    );
    assert!(
        title.contains("rtc-threw:SecurityError"),
        "RTCPeerConnection was not blocked: {title:?}"
    );
    assert!(
        title.contains("rtc-bypass-threw:SecurityError"),
        "RTCPeerConnection was reachable through its prototype's constructor: {title:?}"
    );
    // Every external URI the page asked for must have reached the network
    // handler: it was intercepted, not silently dropped or sent.
    let uris = backend.requested_uris();
    let expected = "https://example.com/leak";
    assert!(
        uris.iter().any(|uri| uri.starts_with(expected)),
        "{expected} never reached the network handler: {uris:?}"
    );

    // A cross-origin iframe is a subframe navigation: it must be cancelled by
    // the frame navigation handler (and its document request is also answered
    // with a 403 by the network handler).
    let deadline = Instant::now() + TIMEOUT;
    assert!(
        pump_until(deadline, || backend.stats().navigations_blocked > 0),
        "the cross-origin iframe was not cancelled: {:?}",
        backend.stats()
    );

    // The shared worker is a scope the document guard script never runs in.
    // Its external fetch must still reach the network handler - the filter is
    // registered for every request source kind - and be answered with a 403.
    let expected = "https://example.com/shared-worker-leak";
    let deadline = Instant::now() + TIMEOUT;
    let seen = pump_until(deadline, || {
        backend
            .requested_uris()
            .iter()
            .any(|uri| uri.starts_with(expected))
    });
    assert!(
        seen,
        "{expected} never reached the network handler from the shared worker: {:?}",
        backend.requested_uris()
    );
    // The worker itself must observe a failed fetch, not a delivered response.
    let deadline = Instant::now() + TIMEOUT;
    let reported = pump_until(deadline, || {
        backend.last_title().is_some_and(|title| {
            title.contains("shared:rejected") || title.contains("shared:resolved")
        })
    });
    let title = backend.last_title().unwrap_or_default();
    assert!(
        reported && title.contains("shared:rejected"),
        "the shared worker did not observe the blocked fetch: {title:?}"
    );
    assert_eq!(
        backend.stats().external_requests_allowed,
        0,
        "a worker request escaped the sandbox: {:?}",
        backend.stats()
    );

    // Rebinding the live web view to another folder must replace the mapping
    // and keep serving pages. The second page also checks that a popup is
    // cancelled, isolated from the first page's resource probes.
    let second = tempfile::tempdir()?;
    std::fs::write(
        second.path().join("index.html"),
        r#"<!doctype html><title>second</title>
<script>
  const popup = window.open('https://example.com/popup');
  document.title = 'popup:' + (popup ? 'object' : 'null');
</script>"#,
    )?;
    let completed_before = backend.stats().navigations_completed;
    let cancelled_before = backend.stats().new_windows_cancelled;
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
    let deadline = Instant::now() + TIMEOUT;
    assert!(
        pump_until(deadline, || backend
            .last_title()
            .is_some_and(|title| title.contains("popup:"))),
        "the second page did not report its popup result: {:?}",
        backend.last_title()
    );
    assert!(
        backend
            .last_title()
            .is_some_and(|title| title.contains("popup:null")),
        "the popup was not cancelled: {:?}",
        backend.last_title()
    );
    assert!(
        backend.stats().new_windows_cancelled > cancelled_before,
        "the new-window handler did not see the popup: {:?}",
        backend.stats()
    );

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
