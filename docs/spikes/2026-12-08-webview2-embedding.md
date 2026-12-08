# Spike: embedding WebView2 in a wallpaper window

- **Date:** 2026-12-08
- **Task:** phase-2 web-engine plan, Task 1
- **Probe:** `examples/webview_probe.rs` (throwaway, not production)
- **Question:** can WebView2 run as a child HWND of an Orrery wallpaper window, on
  the main thread with a plain Win32 message pump, and can it really be
  suspended for pause?

## Environment

- Windows 11 x64, single monitor, Rust 1.99.1.
- WebView2 Runtime 158.0.4370.61 is already installed (`Microsoft Edge WebView2
  Runtime`, registry `pv = 158.0.4370.61`). Nothing was downloaded.
- Crates tried: `wry 0.58.2` (which pulls `webview2-com 0.39.1`).

## What the probe does

1. Creates a top-level Win32 host window and a child "canvas" window inside it,
   mimicking the real nesting (`WorkerW -> wallpaper window -> WebView2`).
2. Embeds WebView2 into the canvas window with
   `wry::WebViewBuilder::new().with_bounds(..).build_as_child(&handle)`, where
   `handle` is a small adapter implementing `HasWindowHandle` over a bare
   `HWND` (via `raw-window-handle` 0.6).
3. Writes a local `index.html` and serves its folder through
   `ICoreWebView2_3::SetVirtualHostNameToFolderMapping("wallpaper.local", ...,
   DENY_CORS)`, then navigates to `https://wallpaper.local/index.html` - the same
   scheme the real web engine will use.
4. The page has a 500 ms timer that posts to Rust over wry IPC, plus a busy
   `requestAnimationFrame` loop so suspension has a measurable CPU effect.
5. Runs a `PeekMessageW`/`DispatchMessageW` pump on the main thread for a
   10 s visible -> 15 s suspended -> 4 s resumed timeline, then exits.

## Evidence

### Embedding, navigation and IPC

`cargo run --example webview_probe` (excerpt; full log in the task report):

```
[     0 ms] main thread id 40412, process id 39976
[    50 ms] windows: host HWND(0x9f0a4c), child HWND(0x170a54), client 800x600
[   470 ms] WebView2 child created
[   471 ms] virtual host mapped, navigating to https://wallpaper.local/index.html
[   502 ms] page-load started: https://wallpaper.local/index.html
[   513 ms] js: event: load
[   514 ms] page-load finished (navigation completed): https://wallpaper.local/index.html
[   999 ms] js: tick 1 at 521 ms
[  1485 ms] page title: "running, ipc=object"
[  1496 ms] js: tick 2 at 1019 ms
...
[ 10004 ms] js: tick 19 at 9521 ms
```

- WebView2 was created as a child of an HWND on the main thread while our own
  message pump was running. No `tao`/`winit` event loop was needed.
- `msedgewebview2.exe` processes really spawn: 6 new PIDs appeared when the
  probe started (`3832, 12732, 27560, 27872, 32744, 35536`), and they were gone
  a few seconds after it exited (WebView2 shuts down asynchronously).
- Navigation completed, JS ran, and IPC messages flowed back into Rust.

### Suspend + CPU

Same run, measured externally over the whole process tree (probe +
`msedgewebview2.exe`, 16 logical processors):

```
visible window:   1.139% CPU over 6 s
suspended window: 0.012% CPU over 8 s
```

and from inside the probe:

```
[ 10479 ms] suspending after 19 timer ticks
[ 10483 ms] TrySuspend completed: error Ok(()), suspended true
[ 10484 ms] IsSuspended = true
[ 25493 ms] probe process CPU while suspended: 0.007% over 15.0 s (0 timer ticks arrived while suspended)
[ 25497 ms] resumed
[ 25508 ms] js: tick 20 at 25023 ms
...
[ 29502 ms] done: 28 timer ticks in total
```

- `SetIsVisible(false)` + `TrySuspend` put the web content to sleep:
  `IsSuspended = true`, **zero** timer ticks arrived during the 15 s suspend
  window, and the whole WebView2 process tree stayed at **0.012%** average CPU,
  far below the 1% pause budget.
- `Resume()` + `SetIsVisible(true)` woke it up; the timer continued (the JS
  `performance.now()` clock had advanced by the suspended time).

## Findings and limitations

1. **wry works without an event-loop framework.** It only needs a Win32 message
   pump on the creating thread; `WebViewBuilder::build_as_child` accepts any
   `HasWindowHandle`, so an Orrery-owned HWND can host it.
2. **COM apartment:** wry calls `CoInitializeEx(COINIT_APARTMENTTHREADED)` on
   the calling thread itself. Everything WebView2-related must stay on that one
   thread; the probe does all COM calls from the pump thread.
3. **wry IPC does not work for `file://` documents.** With a `file:///` page,
   `window.ipc` and `window.chrome.webview` existed and `postMessage` ran, but
   the Rust handler was never called. wry wraps IPC in an `http::Request` built
   from the document URL, and `http::Uri` rejects file URLs:
   `file:///C:/... -> Err(InvalidUri(InvalidFormat))`, while
   `https://wallpaper.local/index.html -> Ok(...)`. The real engine uses the
   virtual host, so this is a note, not a blocker.
4. **Advanced interfaces are reachable through wry.**
   `WebViewExtWindows::{controller, webview, environment, hwnd}` hand out the
   underlying `webview2-com` objects; `ICoreWebView2` can be cast to
   `ICoreWebView2_3` with `windows_core::Interface::cast` for virtual host
   mapping, suspend/resume and event handlers.
5. **Two `windows` crate versions coexist:** Orrery uses `windows 0.101`,
   wry/webview2-com use `windows 0.62`. The boundary is
   `HasWindowHandle`/`raw-window-handle` (an `HWND` passed as `isize`); HWND
   types from the two crates must never be mixed.
6. **Suspend is asynchronous:** `TrySuspend` completes through
   `ICoreWebView2TrySuspendCompletedHandler`; the probe waits with
   `webview2_com::TrySuspendCompletedHandler::wait_for_async_operation`, which
   pumps messages. `IsSuspended` confirms the state.
7. **Child-of-child nesting works:** the WebView2 container HWND is a child of
   the canvas window, which is a child of the host window. The parent HWND is
   opaque to WebView2; embedding into the real wallpaper window is the same
   operation. (This spike did not touch the actual `WorkerW` desktop; that is
   covered by Task 5's integration test.)
8. **WebView2 processes exit asynchronously** after the webview is dropped, a
   few seconds later. Not a leak.

## Decision

**Use `wry 0.58.2` for the WebView2 plumbing, plus direct `webview2-com 0.39`
calls for the interfaces wry does not wrap** (`ICoreWebView2_3` virtual host
mapping/suspend, sandbox settings and event handlers).

Not `webview2-com` alone: wry already handles environment/controller creation,
DPI, the child container HWND, IPC and page-load callbacks, with the full COM
surface still reachable through `WebViewExtWindows`. Task 5 therefore needs
`wry`, `webview2-com`, `windows-core 0.62` (for `Interface`) and
`windows-strings 0.5` (for `HSTRING`) as dependencies.

## API surface Task 5 needs

- `wry::WebViewBuilder::new().with_bounds(Rect).with_ipc_handler(..)
  .with_on_page_load_handler(..).build_as_child(&impl HasWindowHandle)`.
- A `HasWindowHandle` adapter over `HWND` (as in the probe).
- `wry::WebViewExtWindows::{controller, webview}` ->
  `ICoreWebView2Controller` / `ICoreWebView2`.
- `ICoreWebView2Controller::{SetIsVisible, CoreWebView2}`.
- `ICoreWebView2_3::{SetVirtualHostNameToFolderMapping, TrySuspend, IsSuspended,
  Resume}`.
- Event handlers from `webview2-com` on `ICoreWebView2`:
  `NavigationStarting`, `NewWindowRequested`, `PermissionRequested`,
  `WebResourceRequested` (the Task 5 sandbox).
- A Win32 message pump on the same thread as the webview.
