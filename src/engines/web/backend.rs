//! The real WebView2 backend for web wallpapers.
//!
//! A [`WebView2`] embeds a wry web view into an existing wallpaper window and
//! applies Orrery's sandbox to it:
//!
//! - the wallpaper folder is served at `https://wallpaper.local` and nothing
//!   else is reachable,
//! - navigations may only stay inside that origin ([`decide_navigation`]),
//! - every `http(s)` request to another host is answered with a local 403
//!   instead of being sent, until network access is enabled by a setting,
//! - `WebSocket` and `RTCPeerConnection` (which bypass the resource loader)
//!   are stubbed out by an injected script while network access is disabled,
//! - new windows are cancelled and browser permissions are denied according
//!   to [`Permissions`],
//! - developer tools, context menus, host objects, web messages and the
//!   status bar are disabled.
//!
//! Everything here must run on one thread: the thread that owns the wallpaper
//! window and pumps its messages. WebView2 is COM and has thread affinity.

use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Context, anyhow, bail};
use tracing::{debug, info, warn};
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS, COREWEBVIEW2_PERMISSION_KIND,
    COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
    COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_STATE,
    COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
    ICoreWebView2, ICoreWebView2_3, ICoreWebView2_22, ICoreWebView2Environment,
    ICoreWebView2NavigationStartingEventArgs, ICoreWebView2PermissionRequestedEventArgs3,
    ICoreWebView2WebResourceRequestedEventArgs,
};
use webview2_com::{
    DocumentTitleChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, TrySuspendCompletedHandler, WebResourceRequestedEventHandler,
    take_pwstr,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows_core::{BOOL, Interface, PWSTR};
use windows_strings::HSTRING;
use wry::dpi::{PhysicalPosition, PhysicalSize, Position, Size};
use wry::raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use wry::{Rect, WebContext, WebView, WebViewBuilder, WebViewExtWindows};

use super::api::WebViewApi;
use super::engine::WALLPAPER_URL;
use super::policy::{
    NavigationDecision, PermissionKind, Permissions, decide_navigation, permission_allowed,
};

/// Host name the wallpaper folder is served from.
pub const WALLPAPER_HOST: &str = "wallpaper.local";

/// How many request URIs and page titles are kept for diagnostics.
const DIAGNOSTIC_HISTORY: usize = 64;

/// Injected into every frame while external network access is disabled.
///
/// `WebSocket` and `RTCPeerConnection` do not go through the WebView2 resource
/// loader in the document scope, so the `WebResourceRequested` filter never
/// sees them there; the page globals are replaced with throwing stubs
/// instead. The originals are never reachable again from the guarded
/// document.
///
/// A worker global (created from `Worker`/`SharedWorker`/a service worker) is
/// a fresh scope that does not run document initialization scripts, and newer
/// APIs such as `WebTransport` are not guarded. Worker `http(s)` requests are
/// covered by the `WebResourceRequested` filters, which are registered for
/// every request source kind (see [`register_network_filters`]); a WebSocket
/// handshake started inside a worker and WebRTC traffic there are not.
const NETWORK_GUARD_SCRIPT: &str = r#"(() => {
  const guard = (name, native) => {
    if (typeof native !== 'function') {
      return;
    }
    const blocked = function () {
      throw new DOMException(
        name + ' is blocked by Orrery while network access is disabled',
        'SecurityError'
      );
    };
    // The stub keeps its own prototype: sharing the native one would leave
    // `WebSocket.prototype.constructor` pointing at the native constructor,
    // and `new (WebSocket.prototype.constructor)(...)` would open a real
    // socket.
    Object.defineProperty(window, name, {
      configurable: true,
      writable: true,
      value: blocked,
    });
  };
  guard('WebSocket', window.WebSocket);
  guard('RTCPeerConnection', window.RTCPeerConnection);
  guard('webkitRTCPeerConnection', window.webkitRTCPeerConnection);
})();
"#;

/// The wallpaper origin every navigation is checked against.
fn wallpaper_root_url() -> Url {
    Url::parse(WALLPAPER_URL).expect("WALLPAPER_URL is a constant valid URL")
}

/// What the network policy does with one resource request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResourceDecision {
    /// Let WebView2 load the resource.
    Allow,
    /// Answer with a local 403; the request never leaves the machine.
    Block,
}

/// Decide one `http(s)` resource request.
///
/// The wallpaper's own host is always allowed; everything else is blocked
/// unless network access was explicitly enabled.
fn decide_resource(uri: &str, network_enabled: bool) -> ResourceDecision {
    let Ok(url) = Url::parse(uri) else {
        return ResourceDecision::Block;
    };
    if is_wallpaper_url(&url) || network_enabled {
        ResourceDecision::Allow
    } else {
        ResourceDecision::Block
    }
}

/// Decide one resource request whose URI may not have been readable.
///
/// A URI that could not be read is blocked: by default WebView2 would send the
/// request, so "no decision" must never mean "allow".
fn decide_request(uri: Option<&str>, network_enabled: bool) -> ResourceDecision {
    match uri {
        Some(uri) => decide_resource(uri, network_enabled),
        None => ResourceDecision::Block,
    }
}

/// Whether a navigation may proceed, given the URI read from its event args.
///
/// `None` means the URI getter failed; the navigation is cancelled because an
/// unhandled navigation would otherwise be allowed.
fn navigation_allowed(uri: Option<&str>, root_url: &Url) -> bool {
    uri.and_then(|uri| Url::parse(uri).ok())
        .is_some_and(|target| decide_navigation(&target, root_url) == NavigationDecision::Allow)
}

/// What the permission handler does with one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PermissionDecision {
    /// The state to report to WebView2.
    state: COREWEBVIEW2_PERMISSION_STATE,
    /// Whether this request was denied (for the stats).
    denied: bool,
}

/// Decide one browser permission request.
///
/// Permissions are only ever granted to the wallpaper's own origin and only
/// for kinds the policy explicitly allows. An unreadable permission kind or
/// origin is denied: WebView2's default state would otherwise apply.
fn permission_decision(
    kind: Option<COREWEBVIEW2_PERMISSION_KIND>,
    origin: Option<&str>,
    root_url: &Url,
    permissions: &Permissions,
) -> PermissionDecision {
    let from_wallpaper = origin
        .and_then(|origin| Url::parse(origin).ok())
        .is_some_and(|origin| decide_navigation(&origin, root_url) == NavigationDecision::Allow);
    let allowed = from_wallpaper
        && kind
            .and_then(policy_permission_kind)
            .is_some_and(|kind| permission_allowed(kind, permissions));
    if allowed {
        PermissionDecision {
            state: COREWEBVIEW2_PERMISSION_STATE_ALLOW,
            denied: false,
        }
    } else {
        PermissionDecision {
            state: COREWEBVIEW2_PERMISSION_STATE_DENY,
            denied: true,
        }
    }
}

/// Whether `url` addresses the wallpaper's virtual host: the https scheme, the
/// exact host name and the default port.
fn is_wallpaper_url(url: &Url) -> bool {
    url.scheme() == "https" && url.host_str() == Some(WALLPAPER_HOST) && url.port().is_none()
}

/// What the sandbox handlers have seen so far, for tests and logs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebView2Stats {
    /// Navigations the policy checked.
    pub navigations_started: usize,
    /// Navigations cancelled by the policy.
    pub navigations_blocked: usize,
    /// Navigations that finished successfully.
    pub navigations_completed: usize,
    /// Navigations that finished with an error.
    pub navigation_failures: usize,
    /// External requests answered with a local 403.
    pub external_requests_blocked: usize,
    /// External requests let through because network access was enabled.
    pub external_requests_allowed: usize,
    /// `window.open`-style new windows that were cancelled.
    pub new_windows_cancelled: usize,
    /// Browser permission requests denied by the policy.
    pub permissions_denied: usize,
}

/// Atomic copy of [`WebView2Stats`] shared with the WebView2 event callbacks.
#[derive(Debug, Default)]
struct Counters {
    navigations_started: AtomicUsize,
    navigations_blocked: AtomicUsize,
    navigations_completed: AtomicUsize,
    navigation_failures: AtomicUsize,
    external_requests_blocked: AtomicUsize,
    external_requests_allowed: AtomicUsize,
    new_windows_cancelled: AtomicUsize,
    permissions_denied: AtomicUsize,
    /// URIs the network handler saw, oldest first (capped at
    /// [`DIAGNOSTIC_HISTORY`]).
    requested_uris: Mutex<Vec<String>>,
    /// Last document title the page reported.
    last_title: Mutex<Option<String>>,
}

impl Counters {
    fn snapshot(&self) -> WebView2Stats {
        WebView2Stats {
            navigations_started: self.navigations_started.load(Ordering::Relaxed),
            navigations_blocked: self.navigations_blocked.load(Ordering::Relaxed),
            navigations_completed: self.navigations_completed.load(Ordering::Relaxed),
            navigation_failures: self.navigation_failures.load(Ordering::Relaxed),
            external_requests_blocked: self.external_requests_blocked.load(Ordering::Relaxed),
            external_requests_allowed: self.external_requests_allowed.load(Ordering::Relaxed),
            new_windows_cancelled: self.new_windows_cancelled.load(Ordering::Relaxed),
            permissions_denied: self.permissions_denied.load(Ordering::Relaxed),
        }
    }

    /// Remember one resource URI for diagnostics.
    fn record_request(&self, uri: &str) {
        let mut uris = self
            .requested_uris
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if uris.len() < DIAGNOSTIC_HISTORY {
            uris.push(uri.to_owned());
        }
    }

    /// Remember the page's latest document title.
    fn record_title(&self, title: String) {
        *self
            .last_title
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(title);
    }
}

/// The real WebView2 backend: a wry web view with Orrery's sandbox applied.
///
/// It implements [`WebViewApi`] and is driven by
/// [`WebEngine`](super::engine::WebEngine). It is not `Send`: it must stay on
/// the thread whose window it renders into.
pub struct WebView2 {
    /// The live web view; `None` before `create` and after `close`.
    webview: Option<WebView>,
    /// The wallpaper folder served at [`WALLPAPER_HOST`].
    root: Option<PathBuf>,
    /// Browser permissions granted to the wallpaper.
    permissions: Permissions,
    /// Whether external network access has been enabled by a setting.
    network_enabled: Arc<AtomicBool>,
    /// WebView2 user data directory; `None` uses the runtime default.
    data_directory: Option<PathBuf>,
    /// Event handler counters shared with the web view callbacks.
    counters: Arc<Counters>,
}

impl WebView2 {
    /// Create a backend that uses the runtime's default user data directory.
    pub fn new(permissions: Permissions) -> Self {
        Self {
            webview: None,
            root: None,
            permissions,
            network_enabled: Arc::new(AtomicBool::new(false)),
            data_directory: None,
            counters: Arc::new(Counters::default()),
        }
    }

    /// Create a backend whose WebView2 profile lives in `data_directory`.
    ///
    /// A real installation keeps this under the app's data folder: the
    /// directory next to the executable (inside `Program Files`) is not
    /// writable for a bundled app.
    pub fn with_data_directory(permissions: Permissions, data_directory: PathBuf) -> Self {
        Self {
            data_directory: Some(data_directory),
            ..Self::new(permissions)
        }
    }

    /// What the sandbox handlers have seen so far.
    pub fn stats(&self) -> WebView2Stats {
        self.counters.snapshot()
    }

    /// Every resource URI the network handler saw, oldest first (capped).
    ///
    /// Kept for diagnosing sandbox failures: a request that never appears
    /// here never reached WebView2's resource loader.
    pub fn requested_uris(&self) -> Vec<String> {
        self.counters
            .requested_uris
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// The last document title the page reported, if any.
    ///
    /// The integration test uses it as a page-side observation channel: the
    /// page writes its sandbox findings into `document.title`.
    pub fn last_title(&self) -> Option<String> {
        self.counters
            .last_title
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Allow or block external network access for the loaded wallpaper.
    ///
    /// Blocked is the default; a setting may enable it later. The decision
    /// applies to resource requests immediately, and to the injected
    /// `WebSocket`/`RTCPeerConnection` guard the next time a web view is
    /// created (the guard of an already loaded page cannot be changed from
    /// outside without giving the page a way to change it too).
    pub fn set_network_enabled(&mut self, enabled: bool) {
        self.network_enabled.store(enabled, Ordering::Relaxed);
    }

    /// The web view's `ICoreWebView2` cast to the `_3` interface that carries
    /// the virtual host and suspend APIs.
    fn core3(&self) -> anyhow::Result<ICoreWebView2_3> {
        let webview = self
            .webview
            .as_ref()
            .context("the web view is not created")?;
        webview
            .webview()
            .cast()
            .context("casting the WebView2 core to ICoreWebView2_3")
    }

    /// Point the `wallpaper.local` virtual host at `root` on the live view.
    fn map_virtual_host(&mut self, root: &Path) -> anyhow::Result<()> {
        let webview = self
            .webview
            .as_ref()
            .context("the web view is not created")?;
        map_virtual_host_on(&webview.webview(), root)
    }
}

impl WebViewApi for WebView2 {
    fn set_root(&mut self, root: &Path) -> anyhow::Result<()> {
        self.root = Some(root.to_path_buf());
        // A live web view serves the new folder from the next navigation on.
        if self.webview.is_some() {
            self.map_virtual_host(root)?;
        }
        Ok(())
    }

    fn create(&mut self, hwnd: isize) -> anyhow::Result<()> {
        if self.webview.is_some() {
            bail!("the web view is already created");
        }
        let root = self
            .root
            .clone()
            .context("no wallpaper folder was set before creating the web view")?;
        if !root.is_dir() {
            bail!("the wallpaper folder {} is not a directory", root.display());
        }
        let (width, height) = client_size(hwnd).context("reading the wallpaper window size")?;

        let mut context = WebContext::new(self.data_directory.clone());
        let mut builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_bounds(Rect {
                position: Position::Physical(PhysicalPosition::new(0, 0)),
                size: Size::Physical(PhysicalSize::new(width, height)),
            })
            .with_devtools(false);
        if !self.network_enabled.load(Ordering::Relaxed) {
            // All frames, not just the main one: an iframe is a fresh global
            // scope where the page could otherwise reach the unguarded APIs.
            builder = builder.with_initialization_script_for_main_only(NETWORK_GUARD_SCRIPT, false);
        }
        let webview = builder
            .build_as_child(&HwndWindowHandle(hwnd))
            .context("building the WebView2 child")?;

        let core = webview.webview();
        apply_sandbox_settings(&core)?;
        map_virtual_host_on(&core, &root)?;
        register_sandbox_handlers(
            &core,
            &webview.environment(),
            self.permissions,
            &self.network_enabled,
            &self.counters,
        )?;

        self.webview = Some(webview);
        Ok(())
    }

    fn navigate(&mut self, url: &str) -> anyhow::Result<()> {
        let webview = self
            .webview
            .as_ref()
            .context("the web view is not created")?;
        webview.load_url(url).context("navigating the web view")?;
        Ok(())
    }

    fn set_visible(&mut self, visible: bool) -> anyhow::Result<()> {
        let webview = self
            .webview
            .as_ref()
            .context("the web view is not created")?;
        webview
            .set_visible(visible)
            .context("setting the web view visibility")?;
        Ok(())
    }

    fn suspend(&mut self) -> anyhow::Result<()> {
        let core3 = self.core3()?;
        let suspend_core = core3.clone();
        TrySuspendCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                // SAFETY: `handler` is the completed handler TrySuspend expects.
                unsafe { core3.TrySuspend(&handler) }?;
                Ok(())
            }),
            Box::new(move |error_code, _is_suspended| {
                error_code?;
                Ok(())
            }),
        )
        .map_err(|error| anyhow!("suspending the web view failed: {error:?}"))?;
        let mut is_suspended = BOOL(0);
        // SAFETY: `suspend_core` is a live interface and the out pointer is valid.
        unsafe { suspend_core.IsSuspended(&mut is_suspended) }
            .context("reading the web view suspension state")?;
        if is_suspended.as_bool() {
            info!("web view suspended");
            Ok(())
        } else {
            bail!("WebView2 refused to suspend the web view (it may still be visible)")
        }
    }

    fn resume(&mut self) -> anyhow::Result<()> {
        let core3 = self.core3()?;
        let mut is_suspended = BOOL(0);
        // SAFETY: `core3` is a live interface and the out pointer is valid.
        unsafe { core3.IsSuspended(&mut is_suspended) }
            .context("reading the web view suspension state")?;
        if is_suspended.as_bool() {
            // SAFETY: `core3` is a live interface and it is suspended.
            unsafe { core3.Resume() }.context("resuming the web view")?;
            info!("web view resumed");
        }
        Ok(())
    }

    fn close(&mut self) -> anyhow::Result<()> {
        // Dropping the wry web view closes the controller and destroys its
        // child window; the WebView2 processes exit asynchronously afterwards.
        self.webview = None;
        Ok(())
    }
}

/// Apply the mandatory sandbox settings to a web view's core object.
fn apply_sandbox_settings(core: &ICoreWebView2) -> anyhow::Result<()> {
    // SAFETY: `core` is a live COM interface owned by this thread.
    let settings = unsafe { core.Settings() }.context("reading the WebView2 settings")?;
    // SAFETY: `settings` is a live interface and every setter takes a plain bool.
    unsafe {
        settings
            .SetAreDevToolsEnabled(false)
            .context("disabling developer tools")?;
        settings
            .SetAreDefaultContextMenusEnabled(false)
            .context("disabling the default context menus")?;
        settings
            .SetAreHostObjectsAllowed(false)
            .context("disabling host objects")?;
        settings
            .SetIsWebMessageEnabled(false)
            .context("disabling web messages")?;
        settings
            .SetIsStatusBarEnabled(false)
            .context("disabling the status bar")?;
    }
    Ok(())
}

/// Serve `root` at `https://wallpaper.local`.
fn map_virtual_host_on(core: &ICoreWebView2, root: &Path) -> anyhow::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    let core3: ICoreWebView2_3 = core.cast().context("casting to ICoreWebView2_3")?;
    let host = HSTRING::from(WALLPAPER_HOST);
    // The path is an OS string: a wallpaper folder may contain characters
    // that are not valid Unicode, so the HSTRING is built from its UTF-16
    // form instead of a lossy `to_string_lossy` round trip.
    let wide: Vec<u16> = root.as_os_str().encode_wide().collect();
    let folder = HSTRING::from_wide(&wide);
    // SAFETY: `core3` is live and both strings outlive the call.
    unsafe {
        core3.SetVirtualHostNameToFolderMapping(
            &host,
            &folder,
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
        )
    }
    .with_context(|| format!("serving {} at {WALLPAPER_HOST}", root.display()))
}

/// Register the navigation, network, window and permission sandbox handlers.
fn register_sandbox_handlers(
    core: &ICoreWebView2,
    environment: &ICoreWebView2Environment,
    permissions: Permissions,
    network_enabled: &Arc<AtomicBool>,
    counters: &Arc<Counters>,
) -> anyhow::Result<()> {
    let root_url = wallpaper_root_url();
    let mut token = 0i64;

    // The main frame and every subframe share one navigation policy: an
    // iframe is a fresh document that must not escape the wallpaper origin
    // either.
    let started = Arc::clone(counters);
    let navigation_root = root_url.clone();
    let navigation_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            handle_navigation_starting(&args, &navigation_root, &started);
        }
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_NavigationStarting(&navigation_handler, &mut token) }
        .context("subscribing to NavigationStarting")?;

    let started = Arc::clone(counters);
    let frame_root = root_url.clone();
    // The core-level FrameNavigationStarting event reuses the navigation
    // handler type; only the frame's own event has a frame-specific one.
    let frame_navigation_handler =
        NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                handle_navigation_starting(&args, &frame_root, &started);
            }
            Ok(())
        }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_FrameNavigationStarting(&frame_navigation_handler, &mut token) }
        .context("subscribing to FrameNavigationStarting")?;

    let completed = Arc::clone(counters);
    let completed_handler = NavigationCompletedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut success = BOOL(0);
        // SAFETY: `args` is live and `success` is a valid out pointer.
        unsafe { args.IsSuccess(&mut success) }?;
        if success.as_bool() {
            completed
                .navigations_completed
                .fetch_add(1, Ordering::Relaxed);
        } else {
            completed
                .navigation_failures
                .fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_NavigationCompleted(&completed_handler, &mut token) }
        .context("subscribing to NavigationCompleted")?;

    let titles = Arc::clone(counters);
    let title_handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
        let Some(sender) = sender else {
            return Ok(());
        };
        let mut title = PWSTR::null();
        // SAFETY: `sender` is live and `title` is a valid out pointer.
        unsafe { sender.DocumentTitle(&mut title) }?;
        titles.record_title(take_pwstr(title));
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_DocumentTitleChanged(&title_handler, &mut token) }
        .context("subscribing to DocumentTitleChanged")?;

    let windows = Arc::clone(counters);
    let new_window_handler = NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // Without a new window assigned, marking the request handled cancels
        // it.
        // SAFETY: `args` is live.
        unsafe { args.SetHandled(true) }?;
        windows
            .new_windows_cancelled
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_NewWindowRequested(&new_window_handler, &mut token) }
        .context("subscribing to NewWindowRequested")?;

    let denied = Arc::clone(counters);
    let permission_root = root_url;
    let permission_handler = PermissionRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        // SAFETY: `args` is live and `kind` is a valid out pointer.
        let kind = match unsafe { args.PermissionKind(&mut kind) } {
            Ok(()) => Some(kind),
            Err(error) => {
                warn!("reading a permission kind failed ({error}); denying the request");
                None
            }
        };
        let mut uri = PWSTR::null();
        // SAFETY: `args` is live and `uri` is a valid out pointer.
        let origin = match unsafe { args.Uri(&mut uri) } {
            Ok(()) => Some(take_pwstr(uri)),
            Err(error) => {
                warn!("reading a permission origin failed ({error}); denying the request");
                None
            }
        };
        let decision = permission_decision(kind, origin.as_deref(), &permission_root, &permissions);
        if decision.denied {
            denied.permissions_denied.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `args` is live and `state` is a plain value.
        if let Err(error) = unsafe { args.SetState(decision.state) } {
            warn!("reporting a permission decision failed: {error}");
        }
        // Never remember a permission choice in the profile: every request is
        // decided from the policy again. Runtimes without the _3 interface
        // keep the default (save in profile), so the cast is best-effort.
        match args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            Ok(args) => {
                // SAFETY: `args` is live.
                if let Err(error) = unsafe { args.SetSavesInProfile(false) } {
                    warn!("keeping a permission decision out of the profile failed: {error}");
                }
            }
            Err(_) => debug!("this WebView2 runtime has no SavesInProfile setting"),
        }
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_PermissionRequested(&permission_handler, &mut token) }
        .context("subscribing to PermissionRequested")?;

    register_network_filters(core)?;

    let requests = Arc::clone(counters);
    let network = Arc::clone(network_enabled);
    let environment = environment.clone();
    let resource_handler = WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else {
            return Ok(());
        };
        // SAFETY: `args` is live for the duration of the callback.
        let uri = match unsafe { args.Request() }.and_then(|request| {
            let mut uri = PWSTR::null();
            // SAFETY: `request` is live and `uri` is a valid out pointer.
            unsafe { request.Uri(&mut uri) }?;
            Ok(take_pwstr(uri))
        }) {
            Ok(uri) => Some(uri),
            Err(error) => {
                warn!("reading a resource request URI failed ({error}); blocking the request");
                None
            }
        };
        if let Some(uri) = &uri {
            debug!("webview resource request: {uri}");
            requests.record_request(uri);
        }
        match decide_request(uri.as_deref(), network.load(Ordering::Relaxed)) {
            // Requests for the wallpaper host are normally served by the
            // virtual host mapping without reaching this handler; if one does,
            // there is nothing to block.
            ResourceDecision::Allow if uri.as_deref().is_some_and(uri_is_wallpaper) => {}
            ResourceDecision::Allow => {
                requests
                    .external_requests_allowed
                    .fetch_add(1, Ordering::Relaxed);
            }
            ResourceDecision::Block => block_request(&args, &environment, &requests),
        }
        Ok(())
    }));
    // SAFETY: `core` is live on this thread.
    unsafe { core.add_WebResourceRequested(&resource_handler, &mut token) }
        .context("subscribing to WebResourceRequested")?;

    Ok(())
}

/// Police one navigation (main frame or subframe) against the wallpaper
/// origin.
///
/// Cancels the navigation unless it stays inside the wallpaper origin. An
/// unreadable URI is cancelled too: WebView2 allows an unhandled navigation by
/// default. Failures are logged instead of returned, so no error path can
/// accidentally leave the navigation allowed.
fn handle_navigation_starting(
    args: &ICoreWebView2NavigationStartingEventArgs,
    root_url: &Url,
    counters: &Counters,
) {
    counters.navigations_started.fetch_add(1, Ordering::Relaxed);
    let mut uri = PWSTR::null();
    // SAFETY: `args` is live and `uri` is a valid out pointer.
    let uri = match unsafe { args.Uri(&mut uri) } {
        Ok(()) => Some(take_pwstr(uri)),
        Err(error) => {
            warn!("reading a navigation URI failed ({error}); cancelling the navigation");
            None
        }
    };
    if navigation_allowed(uri.as_deref(), root_url) {
        return;
    }
    // SAFETY: `args` is live.
    if let Err(error) = unsafe { args.SetCancel(true) } {
        warn!("cancelling a navigation failed: {error}");
    }
    counters.navigations_blocked.fetch_add(1, Ordering::Relaxed);
}

/// Register the WebView2 resource filters the network handler listens on.
///
/// `ICoreWebView2_22::AddWebResourceRequestedFilterWithRequestSourceKinds` is
/// used when the runtime has it: the legacy filter only raises events for the
/// main frame and its same-origin iframes, so service workers, shared workers
/// and cross-origin iframes could reach the network behind the sandbox's back.
/// On a runtime without the _22 interface the legacy filter is registered
/// instead and the lost worker coverage is logged.
///
/// A WebSocket filter is deliberately not registered:
/// `COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET` suppressed every
/// WebResourceRequested event on the tested runtime (145), and a `ws(s)://`
/// filter with the ALL context never delivered a worker WebSocket handshake.
/// The injected guard still blocks WebSockets in the document scope; a worker
/// WebSocket is the remaining hole.
fn register_network_filters(core: &ICoreWebView2) -> anyhow::Result<()> {
    if let Ok(core22) = core.cast::<ICoreWebView2_22>() {
        for pattern in ["http://*/*", "https://*/*"] {
            let filter = HSTRING::from(pattern);
            // SAFETY: `core22` is live and the filter string outlives the call.
            unsafe {
                core22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    &filter,
                    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )
            }
            .with_context(|| format!("registering the network request filter {pattern}"))?;
        }
        debug!("network filters cover every request source kind");
    } else {
        warn!(
            "this WebView2 runtime lacks ICoreWebView2_22: requests from workers \
             and cross-origin iframes are not covered by the network sandbox"
        );
        for pattern in ["http://*/*", "https://*/*"] {
            let filter = HSTRING::from(pattern);
            // SAFETY: `core` is live and the filter string outlives the call.
            unsafe {
                core.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
            }
            .context("registering the network request filter")?;
        }
    }
    Ok(())
}

/// Answer a resource request with a local 403 so it never leaves the machine.
///
/// Failures are logged and the attempt is still counted: a request the sandbox
/// meant to block must never disappear silently.
fn block_request(
    args: &ICoreWebView2WebResourceRequestedEventArgs,
    environment: &ICoreWebView2Environment,
    counters: &Counters,
) {
    let reason = HSTRING::from("Forbidden");
    let headers = HSTRING::new();
    // SAFETY: `environment` is live; no content stream is given.
    match unsafe { environment.CreateWebResourceResponse(None, 403, &reason, &headers) } {
        Ok(response) => {
            // SAFETY: `args` and `response` are live.
            if let Err(error) = unsafe { args.SetResponse(&response) } {
                warn!("answering a blocked request with 403 failed: {error}");
            }
        }
        Err(error) => warn!("creating the 403 response for a blocked request failed: {error}"),
    }
    counters
        .external_requests_blocked
        .fetch_add(1, Ordering::Relaxed);
}

/// Whether `uri` is a request for the wallpaper's own virtual host.
fn uri_is_wallpaper(uri: &str) -> bool {
    Url::parse(uri).is_ok_and(|url| is_wallpaper_url(&url))
}

/// Map a WebView2 permission kind onto the policy's kinds.
fn policy_permission_kind(kind: COREWEBVIEW2_PERMISSION_KIND) -> Option<PermissionKind> {
    match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => Some(PermissionKind::Camera),
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => Some(PermissionKind::Microphone),
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => Some(PermissionKind::Geolocation),
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => Some(PermissionKind::Notifications),
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => Some(PermissionKind::ClipboardRead),
        // Every other browser permission stays denied: untrusted wallpaper
        // code gets nothing the policy does not explicitly grant.
        _ => None,
    }
}

/// Size of the wallpaper window's client area, in physical pixels.
fn client_size(hwnd: isize) -> anyhow::Result<(u32, u32)> {
    // This is Orrery's own `windows` 0.101 HWND. The raw handle value also
    // crosses into wry through `raw-window-handle`, but the two crates' HWND
    // types are never mixed.
    let window = HWND(hwnd as *mut core::ffi::c_void);
    let mut rect = windows::Win32::Foundation::RECT::default();
    // SAFETY: `window` is the live wallpaper window owned by the caller.
    unsafe { GetClientRect(window, &mut rect) }
        .context("reading the wallpaper window client rect")?;
    let width = (rect.right - rect.left).max(1) as u32;
    let height = (rect.bottom - rect.top).max(1) as u32;
    Ok((width, height))
}

/// `HasWindowHandle` adapter over a bare Win32 `HWND` value.
///
/// wry needs a `raw-window-handle` window handle; the adapter keeps the
/// boundary at the raw `isize` so wry's `windows` 0.62 HWND type and Orrery's
/// `windows` 0.101 HWND type never meet.
struct HwndWindowHandle(isize);

impl HasWindowHandle for HwndWindowHandle {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let hwnd = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let handle = Win32WindowHandle::new(hwnd);
        // SAFETY: the HWND is a live Win32 window for the duration of the
        // returned `WindowHandle` borrow.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION;

    #[test]
    fn wallpaper_host_matches_the_engine_url() {
        assert_eq!(wallpaper_root_url().host_str(), Some(WALLPAPER_HOST));
    }

    #[test]
    fn the_wallpaper_host_is_allowed() {
        assert_eq!(
            decide_resource("https://wallpaper.local/index.html", false),
            ResourceDecision::Allow
        );
        assert_eq!(
            decide_resource("https://wallpaper.local/assets/app.js", false),
            ResourceDecision::Allow
        );
    }

    #[test]
    fn external_requests_are_blocked_by_default() {
        for uri in [
            "https://example.com/pixel.png",
            "http://example.com/",
            "https://cdn.example.com/library.js",
            // The virtual host is only trusted over https, on its default port.
            "http://wallpaper.local/index.html",
            "https://wallpaper.local:8443/index.html",
        ] {
            assert_eq!(
                decide_resource(uri, false),
                ResourceDecision::Block,
                "{uri} must be blocked"
            );
        }
    }

    #[test]
    fn an_enabled_network_setting_allows_external_requests() {
        assert_eq!(
            decide_resource("https://example.com/pixel.png", true),
            ResourceDecision::Allow
        );
    }

    #[test]
    fn unparseable_uris_are_blocked() {
        assert_eq!(decide_resource("", false), ResourceDecision::Block);
        assert_eq!(decide_resource("not a uri", true), ResourceDecision::Block);
    }

    #[test]
    fn an_unreadable_request_uri_is_blocked() {
        // No URI means the COM getter failed: WebView2 would send the request
        // by default, so the sandbox must block it even with network enabled.
        assert_eq!(decide_request(None, false), ResourceDecision::Block);
        assert_eq!(decide_request(None, true), ResourceDecision::Block);
        assert_eq!(
            decide_request(Some("https://wallpaper.local/app.js"), false),
            ResourceDecision::Allow
        );
    }

    #[test]
    fn an_unreadable_navigation_uri_is_cancelled() {
        let root = wallpaper_root_url();

        assert!(!navigation_allowed(None, &root));
        assert!(!navigation_allowed(Some("not a uri"), &root));
        assert!(!navigation_allowed(Some("https://evil.example/"), &root));
        assert!(navigation_allowed(Some(WALLPAPER_URL), &root));
    }

    #[test]
    fn permissions_are_only_granted_to_the_wallpaper_origin() {
        let root = wallpaper_root_url();
        let camera = Permissions {
            camera: true,
            ..Default::default()
        };

        let decision = permission_decision(
            Some(COREWEBVIEW2_PERMISSION_KIND_CAMERA),
            Some("https://wallpaper.local"),
            &root,
            &camera,
        );
        assert_eq!(
            decision,
            PermissionDecision {
                state: COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                denied: false,
            }
        );

        // A different origin gets nothing, even for a granted kind.
        let decision = permission_decision(
            Some(COREWEBVIEW2_PERMISSION_KIND_CAMERA),
            Some("https://evil.example"),
            &root,
            &camera,
        );
        assert_eq!(decision.state, COREWEBVIEW2_PERMISSION_STATE_DENY);
        assert!(decision.denied);
    }

    #[test]
    fn permission_getter_failures_are_denied() {
        let root = wallpaper_root_url();
        let everything = Permissions {
            camera: true,
            microphone: true,
            geolocation: true,
            notifications: true,
            clipboard_read: true,
        };

        // An unreadable kind or origin must deny, never fall back to
        // WebView2's default state.
        for decision in [
            permission_decision(None, Some("https://wallpaper.local"), &root, &everything),
            permission_decision(
                Some(COREWEBVIEW2_PERMISSION_KIND_CAMERA),
                None,
                &root,
                &everything,
            ),
        ] {
            assert_eq!(decision.state, COREWEBVIEW2_PERMISSION_STATE_DENY);
            assert!(decision.denied);
        }
    }

    #[test]
    fn permission_kinds_outside_the_policy_are_denied() {
        let root = wallpaper_root_url();
        let everything = Permissions {
            camera: true,
            microphone: true,
            geolocation: true,
            notifications: true,
            clipboard_read: true,
        };

        let decision = permission_decision(
            Some(COREWEBVIEW2_PERMISSION_KIND_UNKNOWN_PERMISSION),
            Some("https://wallpaper.local"),
            &root,
            &everything,
        );

        assert_eq!(decision.state, COREWEBVIEW2_PERMISSION_STATE_DENY);
        assert!(decision.denied);
    }

    #[test]
    fn create_without_a_wallpaper_folder_is_an_error() {
        let mut backend = WebView2::new(Permissions::default());

        let error = backend.create(42).unwrap_err();

        assert!(
            format!("{error:#}").contains("wallpaper folder"),
            "{error:#}"
        );
    }
}
