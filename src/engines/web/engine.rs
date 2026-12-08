//! The web wallpaper engine: drives a [`WebViewApi`] backend through the
//! same load/pause/resume/stop lifecycle as the video engine.

use anyhow::{Context, bail};

use crate::engines::{Engine, EngineState};
use crate::library::WallpaperEntry;

use super::api::WebViewApi;

/// Where a web wallpaper's entry page is served on the virtual host.
pub const WALLPAPER_URL: &str = "https://wallpaper.local/index.html";

/// A web wallpaper engine driving one monitor's web view.
pub struct WebEngine<A: WebViewApi> {
    api: A,
    state: EngineState,
    hwnd: isize,
    /// Whether the web view exists: `create` runs once until `close`.
    created: bool,
}

impl<A: WebViewApi> WebEngine<A> {
    /// Create an engine that renders into the window `hwnd`.
    pub fn with_api(api: A, hwnd: isize) -> Self {
        Self {
            api,
            state: EngineState::Idle,
            hwnd,
            created: false,
        }
    }
}

impl<A: WebViewApi> Engine for WebEngine<A> {
    fn load(&mut self, wallpaper: &WallpaperEntry) -> anyhow::Result<()> {
        // The folder is bound before every navigation, so a web view reused
        // for a different wallpaper on this monitor serves the new files.
        self.api
            .set_root(&wallpaper.path)
            .context("binding the wallpaper folder")?;
        if !self.created {
            self.api
                .create(self.hwnd)
                .context("creating the web view")?;
            self.created = true;
        }
        // Like the mpv engine unpausing on load: a wallpaper loaded while
        // paused must be running and visible again afterwards.
        if self.state == EngineState::Paused {
            self.api.resume().context("resuming the web view")?;
            self.api.set_visible(true).context("showing the web view")?;
        }
        self.api
            .navigate(WALLPAPER_URL)
            .context("navigating the web view")?;
        self.state = EngineState::Playing;
        Ok(())
    }

    fn pause(&mut self) -> anyhow::Result<()> {
        match self.state {
            EngineState::Playing => {
                self.api.set_visible(false).context("hiding the web view")?;
                if let Err(error) = self.api.suspend() {
                    // The web view is hidden but was not suspended. Staying
                    // `Playing` while hidden would leave nothing able to bring
                    // it back (resume on a playing engine is a no-op), so show
                    // it again before reporting the failure.
                    return Err(match self.api.set_visible(true) {
                        Ok(()) => error.context("suspending the web view"),
                        Err(restore) => error.context(format!(
                            "suspending the web view (showing it again also failed: {restore:#})"
                        )),
                    });
                }
                self.state = EngineState::Paused;
                Ok(())
            }
            EngineState::Paused => Ok(()),
            EngineState::Idle => bail!("cannot pause: no wallpaper is loaded"),
        }
    }

    fn resume(&mut self) -> anyhow::Result<()> {
        match self.state {
            EngineState::Paused => {
                self.api.resume().context("resuming the web view")?;
                self.api.set_visible(true).context("showing the web view")?;
                self.state = EngineState::Playing;
                Ok(())
            }
            EngineState::Playing => Ok(()),
            EngineState::Idle => bail!("cannot resume: no wallpaper is loaded"),
        }
    }

    fn stop(&mut self) -> anyhow::Result<()> {
        if !self.created {
            self.state = EngineState::Idle;
            return Ok(());
        }
        self.api.close().context("closing the web view")?;
        self.created = false;
        self.state = EngineState::Idle;
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> anyhow::Result<()> {
        // Web wallpapers control their own audio inside the page; there is no
        // engine-level volume to set. The settings slider therefore only
        // affects video wallpapers (documented in the web checklist).
        Ok(())
    }

    fn state(&self) -> EngineState {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use crate::engines::{Engine, EngineState};
    use crate::library::{WallpaperEntry, WallpaperKind, WallpaperOrigin};

    use super::*;

    /// `WebViewApi` fake recording every call as a readable string.
    #[derive(Default)]
    struct FakeWebViewApi {
        calls: Vec<String>,
        /// Prefix of the first call that should fail, e.g. `"create"`.
        fail_on: Option<&'static str>,
    }

    impl FakeWebViewApi {
        fn record(&mut self, call: String) -> anyhow::Result<()> {
            self.calls.push(call.clone());
            if self.fail_on.is_some_and(|prefix| call.starts_with(prefix)) {
                anyhow::bail!("fake webview failure");
            }
            Ok(())
        }
    }

    impl WebViewApi for FakeWebViewApi {
        fn set_root(&mut self, root: &Path) -> anyhow::Result<()> {
            self.record(format!("root {}", root.display()))
        }

        fn create(&mut self, hwnd: isize) -> anyhow::Result<()> {
            self.record(format!("create {hwnd}"))
        }

        fn navigate(&mut self, url: &str) -> anyhow::Result<()> {
            self.record(format!("navigate {url}"))
        }

        fn set_visible(&mut self, visible: bool) -> anyhow::Result<()> {
            self.record(format!("visible {visible}"))
        }

        fn suspend(&mut self) -> anyhow::Result<()> {
            self.record("suspend".into())
        }

        fn resume(&mut self) -> anyhow::Result<()> {
            self.record("resume".into())
        }

        fn close(&mut self) -> anyhow::Result<()> {
            self.record("close".into())
        }
    }

    fn wallpaper() -> WallpaperEntry {
        WallpaperEntry {
            id: "id".into(),
            title: "Aurora".into(),
            kind: WallpaperKind::Web,
            path: PathBuf::from("walls/aurora"),
            thumbnail: None,
            origin: WallpaperOrigin::Local,
            sha256: None,
        }
    }

    fn engine() -> WebEngine<FakeWebViewApi> {
        WebEngine::with_api(FakeWebViewApi::default(), 42)
    }

    fn calls(engine: &WebEngine<FakeWebViewApi>) -> Vec<&str> {
        engine.api.calls.iter().map(String::as_str).collect()
    }

    #[test]
    fn load_creates_the_web_view_then_navigates() {
        let mut engine = engine();

        engine.load(&wallpaper()).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/aurora",
                "create 42",
                "navigate https://wallpaper.local/index.html",
            ]
        );
        assert_eq!(engine.state(), EngineState::Playing);
    }

    #[test]
    fn pause_hides_then_suspends() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.api.calls.clear();

        engine.pause().unwrap();

        assert_eq!(calls(&engine), vec!["visible false", "suspend"]);
        assert_eq!(engine.state(), EngineState::Paused);
    }

    #[test]
    fn resume_resumes_then_shows() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.pause().unwrap();
        engine.api.calls.clear();

        engine.resume().unwrap();

        assert_eq!(calls(&engine), vec!["resume", "visible true"]);
        assert_eq!(engine.state(), EngineState::Playing);
    }

    #[test]
    fn stop_closes_the_web_view_and_returns_to_idle() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();

        engine.stop().unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/aurora",
                "create 42",
                "navigate https://wallpaper.local/index.html",
                "close",
            ]
        );
        assert_eq!(engine.state(), EngineState::Idle);
    }

    #[test]
    fn create_error_keeps_the_engine_idle() {
        let mut engine = WebEngine::with_api(
            FakeWebViewApi {
                fail_on: Some("create"),
                ..FakeWebViewApi::default()
            },
            42,
        );

        assert!(engine.load(&wallpaper()).is_err());

        assert_eq!(engine.state(), EngineState::Idle);
        assert_eq!(calls(&engine), vec!["root walls/aurora", "create 42"]);
    }

    #[test]
    fn load_after_stop_recreates_the_web_view() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.stop().unwrap();
        engine.api.calls.clear();

        engine.load(&wallpaper()).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/aurora",
                "create 42",
                "navigate https://wallpaper.local/index.html",
            ]
        );
    }

    #[test]
    fn loading_again_reuses_the_web_view() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.api.calls.clear();

        engine.load(&wallpaper()).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/aurora",
                "navigate https://wallpaper.local/index.html",
            ]
        );
    }

    #[test]
    fn loading_a_different_wallpaper_rebinds_the_folder() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.api.calls.clear();
        let mut other = wallpaper();
        other.id = "other".into();
        other.path = PathBuf::from("walls/other");

        engine.load(&other).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/other",
                "navigate https://wallpaper.local/index.html",
            ],
            "the reused web view must serve the new wallpaper folder"
        );
    }

    #[test]
    fn loading_while_paused_resumes_and_shows() {
        let mut engine = engine();
        engine.load(&wallpaper()).unwrap();
        engine.pause().unwrap();
        engine.api.calls.clear();

        engine.load(&wallpaper()).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "root walls/aurora",
                "resume",
                "visible true",
                "navigate https://wallpaper.local/index.html",
            ]
        );
        assert_eq!(engine.state(), EngineState::Playing);
    }

    #[test]
    fn pause_and_resume_without_a_wallpaper_are_errors() {
        let mut engine = engine();

        assert!(engine.pause().is_err());
        assert!(engine.resume().is_err());
        assert!(calls(&engine).is_empty());
        assert_eq!(engine.state(), EngineState::Idle);
    }

    #[test]
    fn a_failed_suspend_shows_the_web_view_again_and_stays_playing() {
        let mut engine = WebEngine::with_api(
            FakeWebViewApi {
                fail_on: Some("suspend"),
                ..FakeWebViewApi::default()
            },
            42,
        );
        engine.load(&wallpaper()).unwrap();
        engine.api.calls.clear();

        assert!(engine.pause().is_err());

        // Hiding, the failed suspend, and the restore: the wallpaper is
        // visible again and the engine still reports Playing, so a later
        // pause retry or a resume can act on it.
        assert_eq!(
            calls(&engine),
            vec!["visible false", "suspend", "visible true"]
        );
        assert_eq!(engine.state(), EngineState::Playing);

        engine.api.fail_on = None;
        engine.pause().unwrap();
        assert_eq!(engine.state(), EngineState::Paused);
    }

    #[test]
    fn state_transitions_follow_the_lifecycle() {
        let mut engine = engine();
        assert_eq!(engine.state(), EngineState::Idle);

        engine.load(&wallpaper()).unwrap();
        assert_eq!(engine.state(), EngineState::Playing);

        engine.pause().unwrap();
        assert_eq!(engine.state(), EngineState::Paused);

        engine.resume().unwrap();
        assert_eq!(engine.state(), EngineState::Playing);

        engine.stop().unwrap();
        assert_eq!(engine.state(), EngineState::Idle);
    }
}
