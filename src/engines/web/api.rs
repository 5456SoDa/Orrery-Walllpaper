//! The WebView2 operations the web engine needs, behind a trait so the
//! engine's state machine can be unit-tested without a real browser.

use std::path::Path;

/// The subset of the WebView2 API used by [`WebEngine`](super::engine::WebEngine).
///
/// The real backend implements this over WebView2; tests use a fake that
/// records every call.
pub trait WebViewApi {
    /// Serve `root` (the wallpaper folder) at the wallpaper virtual host.
    ///
    /// Called on every load, before navigating: switching wallpapers on one
    /// monitor must serve the new folder, not the one the web view was
    /// created with.
    fn set_root(&mut self, root: &Path) -> anyhow::Result<()>;

    /// Create the web view rendering into the window `hwnd`.
    fn create(&mut self, hwnd: isize) -> anyhow::Result<()>;

    /// Navigate the web view to `url`.
    fn navigate(&mut self, url: &str) -> anyhow::Result<()>;

    /// Show or hide the web view.
    fn set_visible(&mut self, visible: bool) -> anyhow::Result<()>;

    /// Suspend the web view so it stops using CPU while hidden.
    fn suspend(&mut self) -> anyhow::Result<()>;

    /// Resume a suspended web view.
    fn resume(&mut self) -> anyhow::Result<()>;

    /// Close and destroy the web view.
    fn close(&mut self) -> anyhow::Result<()>;
}
