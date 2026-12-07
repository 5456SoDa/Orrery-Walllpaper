//! The mpv-backed video engine: drives libmpv through [`MpvApi`] and
//! validates the bundled `mpv-2.dll`.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};

use crate::library::WallpaperEntry;

use super::mpv_api::MpvApi;
use super::{Engine, EngineState};

/// A video wallpaper engine playing into one monitor's window.
pub struct MpvEngine<A: MpvApi> {
    api: A,
    state: EngineState,
    hwnd: isize,
    /// Whether `api.init` already ran: mpv options are only set once per instance.
    initialized: bool,
    muted: bool,
    volume: u8,
}

impl<A: MpvApi> MpvEngine<A> {
    /// Create an engine that renders into the window `hwnd`.
    pub fn with_api(api: A, hwnd: isize) -> Self {
        Self {
            api,
            state: EngineState::Idle,
            hwnd,
            initialized: false,
            muted: false,
            volume: 100,
        }
    }

    /// Mute or unmute the engine's audio; applied on the next load.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    fn option(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        self.api
            .set_option(name, value)
            .with_context(|| format!("setting mpv option {name}={value}"))
    }
}

impl<A: MpvApi> Engine for MpvEngine<A> {
    fn load(&mut self, wallpaper: &WallpaperEntry) -> anyhow::Result<()> {
        // mpv options such as `wid` are read when the instance initializes, so
        // they are set once, before `init`, and not again for later files.
        if !self.initialized {
            self.option("wid", &self.hwnd.to_string())?;
            self.option("loop-file", "inf")?;
            self.option("hwdec", "auto-safe")?;
            self.option("osc", "no")?;
            self.option("input-default-bindings", "no")?;
            self.option("mute", if self.muted { "yes" } else { "no" })?;
            self.option("volume", &self.volume.to_string())?;
            self.api.init().context("initializing mpv")?;
            self.initialized = true;
        }

        self.api
            .load_file(&wallpaper.path)
            .with_context(|| format!("loading wallpaper {}", wallpaper.path.display()))?;
        self.state = EngineState::Playing;
        Ok(())
    }

    fn pause(&mut self) -> anyhow::Result<()> {
        match self.state {
            EngineState::Playing => {
                self.api
                    .set_property("pause", "true")
                    .context("pausing mpv")?;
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
                self.api
                    .set_property("pause", "false")
                    .context("resuming mpv")?;
                self.state = EngineState::Playing;
                Ok(())
            }
            EngineState::Playing => Ok(()),
            EngineState::Idle => bail!("cannot resume: no wallpaper is loaded"),
        }
    }

    fn stop(&mut self) -> anyhow::Result<()> {
        if self.state == EngineState::Idle {
            return Ok(());
        }
        self.api.command(&["stop"]).context("stopping mpv")?;
        self.state = EngineState::Idle;
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> anyhow::Result<()> {
        self.api
            .set_property("volume", &volume.to_string())
            .context("setting mpv volume")?;
        self.volume = volume;
        Ok(())
    }

    fn state(&self) -> EngineState {
        self.state
    }
}

/// Path of the bundled 64-bit libmpv shared library under `exe_dir`.
pub fn dll_path(exe_dir: &Path) -> PathBuf {
    exe_dir
        .join("vendor")
        .join("mpv")
        .join("x64")
        .join("mpv-2.dll")
}

/// Locate `mpv-2.dll`: next to the executable first, then (in development
/// builds) in the source checkout, and return a clear error when it is missing.
pub fn check_dll(exe_dir: &Path) -> anyhow::Result<PathBuf> {
    let dev_dir = cfg!(debug_assertions).then_some(Path::new(env!("CARGO_MANIFEST_DIR")));
    find_dll(exe_dir, dev_dir).ok_or_else(|| {
        let expected = dll_path(exe_dir);
        match dev_dir {
            Some(dev_dir) => anyhow!(
                "mpv-2.dll (64-bit) not found at {} or {}",
                expected.display(),
                dll_path(dev_dir).display()
            ),
            None => anyhow!("mpv-2.dll (64-bit) not found at {}", expected.display()),
        }
    })
}

fn find_dll(exe_dir: &Path, dev_dir: Option<&Path>) -> Option<PathBuf> {
    [Some(exe_dir), dev_dir]
        .into_iter()
        .flatten()
        .map(dll_path)
        .find(|candidate| candidate.is_file())
}

/// Real libmpv, loaded from `mpv-2.dll` at runtime so a missing or broken DLL
/// is a normal error instead of a process that cannot start at all.
pub struct LibMpv {
    /// Keeps the DLL loaded for as long as the mpv handle exists.
    _library: libloading::Library,
    functions: MpvFunctions,
    handle: MpvHandle,
}

/// Opaque `mpv_handle *` from the libmpv client API.
type MpvHandle = *mut c_void;

/// The libmpv C entry points this engine uses, resolved from the DLL.
#[derive(Clone, Copy)]
struct MpvFunctions {
    create: unsafe extern "C" fn() -> MpvHandle,
    initialize: unsafe extern "C" fn(MpvHandle) -> c_int,
    set_option_string: unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
    set_property_string: unsafe extern "C" fn(MpvHandle, *const c_char, *const c_char) -> c_int,
    command: unsafe extern "C" fn(MpvHandle, *mut *const c_char) -> c_int,
    error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    terminate_destroy: unsafe extern "C" fn(MpvHandle),
}

impl MpvFunctions {
    /// Resolve every entry point from `library`.
    ///
    /// # Safety
    /// The function pointer types must match the libmpv client API, and
    /// `library` must stay loaded while they are called.
    unsafe fn load(library: &libloading::Library) -> anyhow::Result<Self> {
        Ok(Self {
            create: unsafe { *library.get("mpv_create")? },
            initialize: unsafe { *library.get("mpv_initialize")? },
            set_option_string: unsafe { *library.get("mpv_set_option_string")? },
            set_property_string: unsafe { *library.get("mpv_set_property_string")? },
            command: unsafe { *library.get("mpv_command")? },
            error_string: unsafe { *library.get("mpv_error_string")? },
            terminate_destroy: unsafe { *library.get("mpv_terminate_destroy")? },
        })
    }
}

impl LibMpv {
    /// Load `dll` and create an mpv instance. The instance is initialized
    /// later by [`MpvApi::init`], after the options have been set.
    pub fn new(dll: &Path) -> anyhow::Result<Self> {
        // SAFETY: the library stays loaded for the lifetime of `self`, and
        // `MpvFunctions` declares the stable libmpv client signatures.
        let library = unsafe { libloading::Library::new(dll) }
            .with_context(|| format!("loading {} (is it a 64-bit libmpv build?)", dll.display()))?;
        let functions = unsafe { MpvFunctions::load(&library) }
            .with_context(|| format!("resolving mpv symbols from {}", dll.display()))?;
        let handle = unsafe { (functions.create)() };
        if handle.is_null() {
            bail!("mpv_create returned a null handle");
        }
        Ok(Self {
            _library: library,
            functions,
            handle,
        })
    }

    fn check(&self, code: c_int, action: &str) -> anyhow::Result<()> {
        if code >= 0 {
            return Ok(());
        }
        // SAFETY: mpv_error_string returns a static string for any error code.
        let message = unsafe { CStr::from_ptr((self.functions.error_string)(code)) };
        bail!(
            "{action} failed: {} (mpv error {code})",
            message.to_string_lossy()
        )
    }
}

impl Drop for LibMpv {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: the handle came from mpv_create and is destroyed once.
            unsafe { (self.functions.terminate_destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

impl MpvApi for LibMpv {
    fn init(&mut self) -> anyhow::Result<()> {
        let code = unsafe { (self.functions.initialize)(self.handle) };
        self.check(code, "mpv_initialize")
    }

    fn set_option(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        let name_c = CString::new(name)?;
        let value_c = CString::new(value)?;
        let code = unsafe {
            (self.functions.set_option_string)(self.handle, name_c.as_ptr(), value_c.as_ptr())
        };
        self.check(code, &format!("setting option {name}={value}"))
    }

    fn command(&mut self, args: &[&str]) -> anyhow::Result<()> {
        let args: Vec<CString> = args
            .iter()
            .map(|arg| CString::new(*arg))
            .collect::<Result<_, _>>()?;
        let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(std::ptr::null());
        let code = unsafe { (self.functions.command)(self.handle, pointers.as_mut_ptr()) };
        self.check(code, "running mpv command")
    }

    fn load_file(&mut self, path: &Path) -> anyhow::Result<()> {
        let path = path
            .to_str()
            .ok_or_else(|| anyhow!("wallpaper path is not valid UTF-8: {}", path.display()))?;
        self.command(&["loadfile", path])
    }

    fn set_property(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
        let name_c = CString::new(name)?;
        let value_c = CString::new(value)?;
        let code = unsafe {
            (self.functions.set_property_string)(self.handle, name_c.as_ptr(), value_c.as_ptr())
        };
        self.check(code, &format!("setting property {name}={value}"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::library::{WallpaperKind, WallpaperOrigin};

    /// `MpvApi` fake recording every call as a readable string.
    #[derive(Default)]
    struct FakeMpvApi {
        calls: Vec<String>,
        /// Prefix of the first call that should fail, e.g. `"loadfile"`.
        fail_on: Option<&'static str>,
    }

    impl FakeMpvApi {
        fn record(&mut self, call: String) -> anyhow::Result<()> {
            self.calls.push(call.clone());
            if self.fail_on.is_some_and(|prefix| call.starts_with(prefix)) {
                anyhow::bail!("fake mpv failure");
            }
            Ok(())
        }
    }

    impl MpvApi for FakeMpvApi {
        fn init(&mut self) -> anyhow::Result<()> {
            self.record("init".into())
        }

        fn set_option(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
            self.record(format!("option {name}={value}"))
        }

        fn command(&mut self, args: &[&str]) -> anyhow::Result<()> {
            self.record(format!("command {}", args.join(" ")))
        }

        fn load_file(&mut self, path: &Path) -> anyhow::Result<()> {
            self.record(format!("loadfile {}", path.display()))
        }

        fn set_property(&mut self, name: &str, value: &str) -> anyhow::Result<()> {
            self.record(format!("property {name}={value}"))
        }
    }

    fn wallpaper(path: &str) -> WallpaperEntry {
        WallpaperEntry {
            id: "id".into(),
            title: "title".into(),
            kind: WallpaperKind::Video,
            path: PathBuf::from(path),
            thumbnail: None,
            origin: WallpaperOrigin::Local,
            sha256: None,
        }
    }

    fn engine() -> MpvEngine<FakeMpvApi> {
        MpvEngine::with_api(FakeMpvApi::default(), 42)
    }

    fn calls(engine: &MpvEngine<FakeMpvApi>) -> Vec<&str> {
        engine.api.calls.iter().map(String::as_str).collect()
    }

    fn write_dll(dir: &Path) {
        let dll = dll_path(dir);
        std::fs::create_dir_all(dll.parent().unwrap()).unwrap();
        std::fs::write(dll, b"not a real dll").unwrap();
    }

    #[test]
    fn load_sets_locked_options_then_loads_the_file() {
        let mut engine = engine();

        engine.load(&wallpaper("walls/a.mp4")).unwrap();

        assert_eq!(
            calls(&engine),
            vec![
                "option wid=42",
                "option loop-file=inf",
                "option hwdec=auto-safe",
                "option osc=no",
                "option input-default-bindings=no",
                "option mute=no",
                "option volume=100",
                "init",
                "loadfile walls/a.mp4",
            ]
        );
        assert_eq!(engine.state(), EngineState::Playing);
    }

    #[test]
    fn muted_engine_sets_mute_option_on_load() {
        let mut engine = engine();
        engine.set_muted(true);

        engine.load(&wallpaper("a.mp4")).unwrap();

        assert!(calls(&engine).contains(&"option mute=yes"));
    }

    #[test]
    fn volume_set_before_load_is_applied_as_an_option() {
        let mut engine = engine();
        engine.set_volume(35).unwrap();

        engine.load(&wallpaper("a.mp4")).unwrap();

        assert!(calls(&engine).contains(&"option volume=35"));
    }

    #[test]
    fn loading_again_after_stop_reuses_the_initialized_instance() {
        let mut engine = engine();
        engine.load(&wallpaper("a.mp4")).unwrap();
        engine.stop().unwrap();

        engine.load(&wallpaper("b.mp4")).unwrap();

        let calls = calls(&engine);
        assert_eq!(
            &calls[calls.len() - 2..],
            &["command stop", "loadfile b.mp4"]
        );
        assert_eq!(calls.iter().filter(|call| **call == "init").count(), 1);
    }

    #[test]
    fn pause_and_resume_set_the_pause_property() {
        let mut engine = engine();
        engine.load(&wallpaper("a.mp4")).unwrap();

        engine.pause().unwrap();
        assert_eq!(engine.state(), EngineState::Paused);
        engine.resume().unwrap();
        assert_eq!(engine.state(), EngineState::Playing);

        let calls = calls(&engine);
        assert_eq!(
            &calls[calls.len() - 2..],
            &["property pause=true", "property pause=false"]
        );
    }

    #[test]
    fn stop_sends_the_stop_command_and_unloads() {
        let mut engine = engine();
        engine.load(&wallpaper("a.mp4")).unwrap();

        engine.stop().unwrap();

        assert_eq!(engine.state(), EngineState::Idle);
        assert_eq!(calls(&engine).last(), Some(&"command stop"));
    }

    #[test]
    fn set_volume_sets_the_volume_property() {
        let mut engine = engine();

        engine.set_volume(50).unwrap();

        assert_eq!(calls(&engine), vec!["property volume=50"]);
    }

    #[test]
    fn state_transitions_follow_the_lifecycle() {
        let mut engine = engine();
        assert_eq!(engine.state(), EngineState::Idle);

        engine.load(&wallpaper("a.mp4")).unwrap();
        assert_eq!(engine.state(), EngineState::Playing);

        engine.pause().unwrap();
        assert_eq!(engine.state(), EngineState::Paused);

        engine.resume().unwrap();
        assert_eq!(engine.state(), EngineState::Playing);

        engine.stop().unwrap();
        assert_eq!(engine.state(), EngineState::Idle);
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
    fn load_failure_keeps_the_engine_idle() {
        let mut engine = MpvEngine::with_api(
            FakeMpvApi {
                fail_on: Some("loadfile"),
                ..FakeMpvApi::default()
            },
            42,
        );

        assert!(engine.load(&wallpaper("a.mp4")).is_err());

        assert_eq!(engine.state(), EngineState::Idle);
    }

    #[test]
    fn dll_path_is_the_vendored_x64_dll() {
        let path = dll_path(Path::new("C:\\app"));

        assert_eq!(
            path,
            Path::new("C:\\app")
                .join("vendor")
                .join("mpv")
                .join("x64")
                .join("mpv-2.dll")
        );
    }

    #[test]
    fn check_dll_returns_the_dll_next_to_the_executable() {
        let dir = tempfile::tempdir().unwrap();
        write_dll(dir.path());

        assert_eq!(check_dll(dir.path()).unwrap(), dll_path(dir.path()));
    }

    #[test]
    fn check_dll_without_a_dll_mentions_mpv_2_dll() {
        let dir = tempfile::tempdir().unwrap();

        match check_dll(dir.path()) {
            // A developer may keep the real DLL in the source tree; the dev
            // fallback then legitimately finds it.
            Ok(found) => assert_eq!(found, dll_path(Path::new(env!("CARGO_MANIFEST_DIR")))),
            Err(error) => {
                let message = format!("{error:#}");
                assert!(message.contains("mpv-2.dll"), "{message}");
            }
        }
    }

    #[test]
    fn find_dll_prefers_exe_dir_over_dev_dir() {
        let exe = tempfile::tempdir().unwrap();
        let dev = tempfile::tempdir().unwrap();
        write_dll(exe.path());
        write_dll(dev.path());

        assert_eq!(
            find_dll(exe.path(), Some(dev.path())),
            Some(dll_path(exe.path()))
        );
    }

    #[test]
    fn find_dll_falls_back_to_dev_dir() {
        let exe = tempfile::tempdir().unwrap();
        let dev = tempfile::tempdir().unwrap();
        write_dll(dev.path());

        assert_eq!(
            find_dll(exe.path(), Some(dev.path())),
            Some(dll_path(dev.path()))
        );
    }

    #[test]
    fn find_dll_missing_everywhere_is_none() {
        let exe = tempfile::tempdir().unwrap();
        let dev = tempfile::tempdir().unwrap();

        assert_eq!(find_dll(exe.path(), Some(dev.path())), None);
        assert_eq!(find_dll(exe.path(), None), None);
    }

    #[test]
    fn libmpv_reports_a_dll_that_cannot_be_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let dll = dir.path().join("mpv-2.dll");
        std::fs::write(&dll, b"not a real dll").unwrap();

        let Err(error) = LibMpv::new(&dll) else {
            panic!("expected loading a fake DLL to fail");
        };
        let message = format!("{error:#}");
        assert!(message.contains("mpv-2.dll"), "{message}");
    }
}
