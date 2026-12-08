//! Spike probe: embed WebView2 as a child of a Win32 window.
//!
//! Throwaway code from the phase-2 web-engine plan (Task 1), not production.
//! It proves that:
//!
//! - WebView2 can be created as a child HWND on the main thread while a plain
//!   Win32 message pump is running,
//! - a local wallpaper folder served through WebView2's virtual host mapping
//!   can run HTML/JS that talks back to Rust over wry's IPC,
//! - `SetIsVisible(false)` + `TrySuspend` really stops the web content.
//!
//! Run with `cargo run --example webview_probe`. It logs to stdout, runs for
//! about 30 seconds and exits on its own; no window interaction is needed.

use std::num::NonZeroIsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS, ICoreWebView2_3,
};
use webview2_com::TrySuspendCompletedHandler;
use windows::Win32::Foundation::{FILETIME, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WM_QUIT, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};
use windows_core::Interface;
use windows_strings::HSTRING;
use wry::dpi::{PhysicalPosition, PhysicalSize, Position, Size};
use wry::raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use wry::{Rect, WebViewBuilder, WebViewExtWindows};

/// Host name the wallpaper folder is mapped to, as in the real web engine.
const WALLPAPER_HOST: &str = "wallpaper.local";

/// How long the web content runs visibly before being suspended.
const VISIBLE: Duration = Duration::from_secs(10);
/// How long the web content stays suspended.
const SUSPENDED: Duration = Duration::from_secs(15);
/// How long the web content runs again after resuming.
const RESUMED: Duration = Duration::from_secs(4);

const WINDOW_CLASS: PCWSTR = w!("OrreryWebviewProbe");

/// Timeline phase of the probe.
#[derive(Clone, Copy)]
enum Phase {
    Visible,
    Suspended,
    Resumed,
}

/// Local page: a timer that reports to Rust, and a busy animation frame loop so
/// that suspending has a measurable CPU effect.
const HTML: &str = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Orrery WebView2 probe</title></head>
<body>
<h1>Orrery WebView2 probe</h1>
<p>ticks: <span id="ticks">0</span></p>
<script>
  window.addEventListener('error', (event) => { document.title = 'js error: ' + event.message; });
  document.title = 'running, ipc=' + typeof window.ipc;
  let ticks = 0;
  const ticksElement = document.getElementById('ticks');
  window.addEventListener('load', () => window.ipc.postMessage('event: load'));
  setInterval(() => {
    ticks += 1;
    ticksElement.textContent = ticks;
    window.ipc.postMessage('tick ' + ticks + ' at ' + Math.round(performance.now()) + ' ms');
  }, 500);
  function burn() {
    let value = 0;
    for (let i = 0; i < 20000; i += 1) {
      value += Math.sqrt(i) * Math.sin(i);
    }
    window.__burn = value;
    requestAnimationFrame(burn);
  }
  requestAnimationFrame(burn);
</script>
</body>
</html>
"#;

fn main() -> anyhow::Result<()> {
    let start = Instant::now();
    let log = move |message: &str| println!("[{:>6} ms] {message}", start.elapsed().as_millis());
    log(&format!(
        "main thread id {}, process id {}",
        unsafe { GetCurrentThreadId() },
        std::process::id()
    ));

    let host = create_host_window().context("creating the probe window")?;
    let canvas = create_canvas_window(host).context("creating the wallpaper-like child")?;
    let mut client_rect = Default::default();
    unsafe { GetClientRect(canvas, &mut client_rect) }.context("reading the child client rect")?;
    log(&format!(
        "windows: host {host:?}, child {canvas:?}, client {}x{}",
        client_rect.right, client_rect.bottom
    ));

    // The probe serves a real HTML file from a folder, like a wallpaper serves
    // its own files through a virtual host.
    let html_dir = std::env::temp_dir().join("orrery-webview-probe");
    std::fs::create_dir_all(&html_dir).context("creating the probe HTML folder")?;
    std::fs::write(html_dir.join("index.html"), HTML).context("writing the probe HTML")?;

    let ticks = Arc::new(AtomicUsize::new(0));
    let ipc_ticks = Arc::clone(&ticks);
    let ipc_log = log;
    let page_log = log;
    let webview = WebViewBuilder::new()
        .with_bounds(Rect {
            position: Position::Physical(PhysicalPosition::new(0, 0)),
            size: Size::Physical(PhysicalSize::new(
                client_rect.right.max(1) as u32,
                client_rect.bottom.max(1) as u32,
            )),
        })
        .with_devtools(false)
        .with_on_page_load_handler(move |event, url| {
            let event = match event {
                wry::PageLoadEvent::Started => "started",
                wry::PageLoadEvent::Finished => "finished (navigation completed)",
            };
            page_log(&format!("page-load {event}: {url}"));
        })
        .with_ipc_handler(move |request| {
            let body = request.body().clone();
            if body.contains("tick ") {
                ipc_ticks.fetch_add(1, Ordering::Relaxed);
            }
            ipc_log(&format!("js: {body}"));
        })
        .build_as_child(&HwndWindowHandle(canvas))
        .context("building the WebView2 child")?;
    log("WebView2 child created");

    // Map the wallpaper folder to its own origin and load the page from there:
    // this is the sandbox-friendly URL scheme the real web engine will use.
    let core3 = core3(&webview)?;
    // SAFETY: the core webview is live on this thread and both HSTRINGs
    // outlive the call.
    unsafe {
        core3.SetVirtualHostNameToFolderMapping(
            &HSTRING::from(WALLPAPER_HOST),
            &HSTRING::from(html_dir.to_string_lossy().as_ref()),
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
        )
    }
    .context("mapping the wallpaper folder to its virtual host")?;
    let url = format!("https://{WALLPAPER_HOST}/index.html");
    webview.load_url(&url).context("navigating the webview")?;
    log(&format!("virtual host mapped, navigating to {url}"));

    // Message pump with the probe's phase timeline.
    let mut phase = Phase::Visible;
    let mut phase_started = Instant::now();
    let mut inspected = false;
    let mut suspended_cpu = 0;
    let mut ticks_at_suspend = 0;
    let mut message = MSG::default();
    loop {
        // SAFETY: the message struct is live and owned by this thread.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                break;
            }
            // SAFETY: standard Win32 message dispatch on the owning thread.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        if !inspected && phase_started.elapsed() >= Duration::from_secs(1) {
            inspected = true;
            let _ = webview.evaluate_script_with_callback("document.title", move |title| {
                log(&format!("page title: {title}"));
            });
        }

        match phase {
            Phase::Visible if phase_started.elapsed() >= VISIBLE => {
                ticks_at_suspend = ticks.load(Ordering::Relaxed);
                log(&format!("suspending after {ticks_at_suspend} timer ticks"));
                if let Err(error) = suspend(&webview, log) {
                    log(&format!("suspend failed: {error:?}"));
                    break;
                }
                suspended_cpu = process_cpu_100ns();
                phase = Phase::Suspended;
                phase_started = Instant::now();
            }
            Phase::Suspended if phase_started.elapsed() >= SUSPENDED => {
                let wall = phase_started.elapsed().as_secs_f64();
                let cpu = process_cpu_100ns().saturating_sub(suspended_cpu);
                let cores = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(1) as f64;
                log(&format!(
                    "probe process CPU while suspended: {:.3}% over {wall:.1} s ({} timer ticks arrived while suspended)",
                    cpu as f64 / 10_000_000.0 / wall / cores * 100.0,
                    ticks.load(Ordering::Relaxed) - ticks_at_suspend
                ));
                if let Err(error) = resume(&webview) {
                    log(&format!("resume failed: {error:?}"));
                    break;
                }
                log("resumed");
                phase = Phase::Resumed;
                phase_started = Instant::now();
            }
            Phase::Resumed if phase_started.elapsed() >= RESUMED => break,
            _ => {}
        }

        std::thread::sleep(Duration::from_millis(10));
    }

    log(&format!(
        "done: {} timer ticks in total",
        ticks.load(Ordering::Relaxed)
    ));
    drop(webview);
    // SAFETY: both windows belong to this thread and are no longer used.
    unsafe {
        let _ = DestroyWindow(canvas);
        let _ = DestroyWindow(host);
    }
    Ok(())
}

/// A `HasWindowHandle` adapter over a bare Win32 `HWND`.
///
/// This is what lets `wry` build a child webview for an HWND that the app owns
/// (here: the wallpaper-like child window, later: the wallpaper window).
struct HwndWindowHandle(HWND);

impl HasWindowHandle for HwndWindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(hwnd);
        // SAFETY: the HWND is a live Win32 window handle for the duration of
        // the returned `WindowHandle` borrow.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

/// The webview's `ICoreWebView2` cast to `ICoreWebView2_3`, which carries the
/// virtual host mapping and suspend APIs.
fn core3(webview: &wry::WebView) -> anyhow::Result<ICoreWebView2_3> {
    // SAFETY: the controller belongs to the webview created on this thread.
    let core = unsafe { webview.controller().CoreWebView2() }.context("reading CoreWebView2")?;
    core.cast().context("casting to ICoreWebView2_3")
}

/// Register the probe window class and create the top-level host window.
fn create_host_window() -> anyhow::Result<HWND> {
    let instance = module_instance()?;
    register_window_class(instance)?;
    // SAFETY: the class was registered above and the remaining arguments are
    // plain values; the window owns no borrowed data.
    let host = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            WINDOW_CLASS,
            w!("Orrery WebView2 probe"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            800,
            600,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .context("CreateWindowExW(host)")?;
    // SAFETY: `host` is a live window created above.
    let _ = unsafe { ShowWindow(host, SW_SHOW) };
    Ok(host)
}

/// Create the child window the webview is embedded into, mimicking the real
/// `WorkerW -> wallpaper window -> WebView2` nesting.
fn create_canvas_window(host: HWND) -> anyhow::Result<HWND> {
    let instance = module_instance()?;
    // SAFETY: `host` is the parent window and the class is registered.
    let canvas = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            WINDOW_CLASS,
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            800,
            600,
            Some(host),
            None,
            Some(instance),
            None,
        )
    }
    .context("CreateWindowExW(canvas)")?;
    Ok(canvas)
}

fn module_instance() -> anyhow::Result<HINSTANCE> {
    // SAFETY: asking for this module's handle needs no preconditions.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .context("reading this module's instance handle")?;
    Ok(HINSTANCE(module.0))
}

fn register_window_class(instance: HINSTANCE) -> anyhow::Result<()> {
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: WINDOW_CLASS,
        ..Default::default()
    };
    // SAFETY: `class` is a fully initialized class description that lives
    // through the call.
    let atom = unsafe { RegisterClassW(&class) };
    if atom == 0 {
        return Err(anyhow!("RegisterClassW failed"));
    }
    Ok(())
}

/// Default handling is enough: the probe drives itself from the message loop.
///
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

/// Hide the webview and ask WebView2 to suspend it.
fn suspend(webview: &wry::WebView, log: impl Fn(&str) + Copy + 'static) -> anyhow::Result<()> {
    let controller = webview.controller();
    // SAFETY: the controller belongs to the webview created on this thread.
    unsafe { controller.SetIsVisible(false) }.context("hiding the webview")?;
    let core3 = core3(webview)?;
    let suspend_core = core3.clone();
    TrySuspendCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // SAFETY: the handler is the completed handler the call requires.
            unsafe { suspend_core.TrySuspend(&handler) }?;
            Ok(())
        }),
        Box::new(move |error_code, is_suspended| {
            log(&format!(
                "TrySuspend completed: error {error_code:?}, suspended {is_suspended}"
            ));
            Ok(())
        }),
    )
    .map_err(|error| anyhow!("TrySuspend: {error:?}"))?;

    let mut is_suspended = windows_core::BOOL(0);
    // SAFETY: `core3` is a live interface and the out pointer is valid.
    unsafe { core3.IsSuspended(&mut is_suspended) }.context("reading IsSuspended")?;
    log(&format!("IsSuspended = {}", is_suspended.as_bool()));
    Ok(())
}

/// Resume the webview and show it again.
fn resume(webview: &wry::WebView) -> anyhow::Result<()> {
    let core3 = core3(webview)?;
    // SAFETY: `core3` is a live interface.
    unsafe { core3.Resume() }.context("resuming the webview")?;
    // SAFETY: the controller belongs to the webview created on this thread.
    unsafe { webview.controller().SetIsVisible(true) }.context("showing the webview")?;
    Ok(())
}

/// The probe process's own CPU time (kernel + user), in 100 ns units.
fn process_cpu_100ns() -> u64 {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: the pseudo handle is always valid and the FILETIME pointers are
    // live for the call.
    let result = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if result.is_err() {
        return 0;
    }
    filetime_100ns(kernel) + filetime_100ns(user)
}

fn filetime_100ns(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}
