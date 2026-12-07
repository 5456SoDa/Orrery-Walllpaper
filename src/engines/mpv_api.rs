//! The libmpv operations the mpv engine needs, behind a trait so the engine's
//! call sequence can be unit-tested without a real player or DLL.

use std::path::Path;

/// One event delivered by the libmpv event queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MpvEvent {
    /// Playback of the current file ended. `error` is set when it failed.
    EndFile { error: Option<String> },
    /// An event the engine does not act on.
    Other,
}

/// The subset of the libmpv client API used by [`MpvEngine`](super::mpv::MpvEngine).
///
/// [`LibMpv`](super::mpv::LibMpv) is the real implementation, loaded from
/// `mpv-2.dll` at runtime; tests use a fake that records every call.
pub trait MpvApi {
    /// Initialize the mpv instance. Options must be set before this is called.
    fn init(&mut self) -> anyhow::Result<()>;

    /// Set an mpv option by name, e.g. `wid` or `hwdec`.
    fn set_option(&mut self, name: &str, value: &str) -> anyhow::Result<()>;

    /// Run an mpv command, e.g. `["stop"]`.
    fn command(&mut self, args: &[&str]) -> anyhow::Result<()>;

    /// Load `path` for playback.
    fn load_file(&mut self, path: &Path) -> anyhow::Result<()>;

    /// Set a runtime mpv property, e.g. `pause` or `volume`.
    fn set_property(&mut self, name: &str, value: &str) -> anyhow::Result<()>;

    /// Poll one pending event without blocking; `None` when the queue is empty.
    fn poll_event(&mut self) -> anyhow::Result<Option<MpvEvent>>;
}
