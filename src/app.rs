//! Application wiring: builds every subsystem, runs the event loop, and
//! reports diagnostics about the environment.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use anyhow::{Context, anyhow};
use tracing::{error, info, warn};
use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, RegisterWindowMessageW,
    WM_DISPLAYCHANGE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::config::Config;
use crate::engines::{Engine, EngineManager, LibMpv, MpvEngine, check_dll};
use crate::ipc::{self, Request, Response};
use crate::library::Library;
use crate::rules::{self, ManualOverride, PlaybackState, SystemState};
use crate::ui::{self, UiAction, UiController};
use crate::win::autostart;
use crate::win::desktop::{self, DesktopHost, MonitorInfo};
use crate::win::system_state::{Rect, read_system_state};
use crate::win::tray::{self, TrayAction, TrayHandle};

/// How often the playback rules are re-evaluated.
const RULES_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// How long an IPC client waits for the app to answer.
const IPC_REPLY_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

/// A snapshot of the environment, printed by `orrery diagnose`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    /// Operating system name.
    pub os: String,
    /// CPU architecture, e.g. `x86_64`.
    pub arch: String,
    /// One description per attached monitor.
    pub monitors: Vec<String>,
    /// Whether the `WorkerW` window behind the desktop icons exists.
    pub workerw_found: bool,
    /// Path of `mpv-2.dll`, or a readable message when it is missing.
    pub mpv_dll: String,
    /// Whether the WebView2 runtime is installed.
    pub webview2: bool,
    /// Location of the persisted configuration.
    pub config_path: String,
    /// Fullscreen, power and remote-desktop state right now.
    pub state: SystemState,
}

/// Render diagnostics as one `field: value` line per field.
pub fn format_diagnostics(d: &Diagnostics) -> String {
    let mut lines = vec![
        format!("os: {}", d.os),
        format!("arch: {}", d.arch),
        format!("monitors: {}", d.monitors.len()),
    ];
    lines.extend(d.monitors.iter().map(|monitor| format!("  {monitor}")));
    lines.push(format!(
        "workerw: {}",
        if d.workerw_found {
            "found"
        } else {
            "not found"
        }
    ));
    lines.push(format!("mpv dll: {}", d.mpv_dll));
    lines.push(format!(
        "webview2: {}",
        if d.webview2 { "installed" } else { "missing" }
    ));
    lines.push(format!("config: {}", d.config_path));
    lines.push(format!(
        "power: {}",
        if d.state.on_battery {
            "battery"
        } else {
            "plugged in"
        }
    ));
    lines.push(format!(
        "remote desktop: {}",
        if d.state.remote_desktop { "yes" } else { "no" }
    ));
    lines.push(format!(
        "fullscreen: {}",
        if d.state.fullscreen { "yes" } else { "no" }
    ));
    lines.push(format!(
        "foreground: {}",
        d.state.foreground_process.as_deref().unwrap_or("unknown")
    ));
    lines.join("\n")
}

/// Collect diagnostics from this machine. Works without a running app and
/// without an attached desktop: missing pieces are reported, never fatal.
pub fn collect_diagnostics() -> Diagnostics {
    Diagnostics {
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        monitors: desktop::attached_monitors()
            .iter()
            .map(|monitor| monitor_label(&monitor.device, monitor.rect, monitor.primary))
            .collect(),
        workerw_found: desktop::workerw_found(),
        mpv_dll: mpv_dll_summary(),
        webview2: webview2_available(),
        config_path: Config::path().display().to_string(),
        state: read_system_state(),
    }
}

/// One monitor as a diagnostic line: device, resolution and primary flag.
fn monitor_label(device: &str, rect: Rect, primary: bool) -> String {
    format!(
        "{} {}x{}{}",
        device,
        rect.right - rect.left,
        rect.bottom - rect.top,
        if primary { " (primary)" } else { "" }
    )
}

/// The mpv DLL path, or a readable message when it cannot be found.
fn mpv_dll_summary() -> String {
    match check_dll(&exe_dir()) {
        Ok(path) => path.display().to_string(),
        Err(error) => format!("missing: {error:#}"),
    }
}

/// Directory of the running executable.
fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default()
}

/// Whether the WebView2 runtime is installed in one of its standard locations.
fn webview2_available() -> bool {
    ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|root| {
            PathBuf::from(root)
                .join("Microsoft")
                .join("EdgeWebView")
                .join("Application")
        })
        .any(|dir| dir.is_dir())
}

// ---------------------------------------------------------------------------
// App events
// ---------------------------------------------------------------------------

/// Something the running app has to react to, from any subsystem.
#[derive(Debug)]
pub enum AppEvent {
    /// The user picked an action in the tray menu.
    Tray(TrayAction),
    /// A CLI client sent a request; the answer goes back over `respond`.
    Ipc {
        request: Request,
        respond: Sender<Response>,
    },
    /// The user changed something in the settings window.
    Ui(UiAction),
    /// One second elapsed: re-evaluate the playback rules.
    Tick,
}

/// Options for opening the GUI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    /// Start hidden in the tray instead of showing the settings window.
    pub minimized: bool,
}

/// Open the GUI with default options.
pub fn run_app() -> anyhow::Result<()> {
    run_app_with(LaunchOptions::default())
}

/// Open the GUI, wiring every subsystem together.
///
/// Order: logging, single instance, config and library, the desktop host, one
/// mpv engine per monitor, the tray, the IPC server, the rules poll, and
/// finally the Slint event loop on this (the main) thread. The desktop host is
/// created here because it must live on the thread whose message loop receives
/// shell broadcasts such as `TaskbarCreated`.
pub fn run_app_with(options: LaunchOptions) -> anyhow::Result<()> {
    let _log_guard = crate::logging::init()?;
    info!("Orrery starting (minimized: {})", options.minimized);

    let _instance =
        match ipc::acquire_single_instance().context("acquiring the single-instance guard")? {
            Some(guard) => guard,
            None => {
                // Another instance owns the desktop and the pipe: ask it for
                // diagnostics and leave.
                info!("another Orrery instance is running; asking it for diagnostics");
                match ipc::send_request(&Request::Diagnose) {
                    Ok(Response::Data(text)) => println!("{text}"),
                    Ok(Response::Ok) => {}
                    Ok(Response::Error(error)) => warn!("the running instance reported: {error}"),
                    Err(error) => warn!("could not reach the running instance: {error:#}"),
                }
                return Ok(());
            }
        };

    let config_path = Config::path();
    let library_path = data_dir().join("library.json");
    let config = Config::load_from(&config_path);
    let library = Library::load_from(&library_path);
    info!(
        "config: {} ({} wallpapers in the library)",
        config_path.display(),
        library.walls.len()
    );

    let desktop = DesktopHost::attach().context("attaching to the desktop")?;
    for monitor in desktop.monitors() {
        info!(
            "monitor: {}",
            monitor_label(&monitor.device, monitor.rect, monitor.primary)
        );
    }
    let engines = create_engines(&exe_dir(), desktop.monitors(), &config);

    let mut state = AppState {
        config,
        library,
        config_path,
        library_path,
        desktop,
        engines,
        manual: ManualOverride::None,
        playback: PlaybackGate::default(),
    };
    if let Err(error) = state.apply_assignments() {
        warn!("loading the configured wallpapers failed: {error:#}");
    }
    let volume = state.config.general.volume;
    if let Err(error) = state.engines.set_volume_all(volume) {
        warn!("setting the volume failed: {error:#}");
    }

    let (event_sender, event_receiver) = mpsc::channel::<AppEvent>();
    let (ui_sender, ui_receiver) = mpsc::channel::<UiAction>();

    // The tray thread speaks TrayAction and the Slint callbacks speak
    // UiAction; both are forwarded into the single app event queue.
    let (tray_sender, tray_receiver) = mpsc::channel();
    let tray: TrayHandle = tray::spawn_tray(tray_sender).context("starting the tray icon")?;
    forward(tray_receiver, event_sender.clone(), AppEvent::Tray)?;
    forward(ui_receiver, event_sender.clone(), AppEvent::Ui)?;

    spawn_ipc_server(event_sender.clone())?;
    spawn_rules_poll(event_sender.clone())?;

    let state = Rc::new(RefCell::new(state));
    let message_window = create_message_window(Rc::clone(&state))?;

    let model = {
        let state = state.borrow();
        ui::model_from(&state.config, &state.library, state.desktop.monitors())
    };
    let pump_state = Rc::clone(&state);
    let pump = move |controller: &UiController| {
        pump_events(&pump_state, &event_receiver, controller);
    };
    let ui_result = ui::run_ui(model, ui_sender, options.minimized, pump);

    DESKTOP_CONTEXT.with(|context| context.borrow_mut().take());
    let _ = unsafe { DestroyWindow(message_window) };
    drop(tray);
    info!("Orrery stopped");
    ui_result
}

/// The directory holding Orrery's persisted files: `%APPDATA%\Orrery`.
fn data_dir() -> PathBuf {
    Config::path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Subsystems
// ---------------------------------------------------------------------------

/// Create one mpv engine per monitor. A monitor without an engine (for
/// example because `mpv-2.dll` is missing) is reported and skipped: the app
/// still runs for the tray, the UI and the CLI.
fn create_engines(exe_dir: &Path, monitors: &[MonitorInfo], config: &Config) -> EngineManager {
    let mut engines: BTreeMap<String, Box<dyn Engine>> = BTreeMap::new();
    match check_dll(exe_dir) {
        Ok(dll) => {
            for monitor in monitors {
                match LibMpv::new(&dll) {
                    Ok(api) => {
                        let mut engine = MpvEngine::with_api(api, monitor.hwnd.0 as isize);
                        engine.set_muted(config.general.mute);
                        engines.insert(monitor.device.clone(), Box::new(engine));
                    }
                    Err(error) => {
                        warn!(
                            "creating an mpv engine for {} failed: {error:#}",
                            monitor.device
                        );
                    }
                }
            }
        }
        Err(error) => warn!("running without video engines: {error:#}"),
    }
    EngineManager::new(engines)
}

/// Forward everything received on `receiver` into the app event queue.
fn forward<T: Send + 'static>(
    receiver: Receiver<T>,
    sender: Sender<AppEvent>,
    wrap: fn(T) -> AppEvent,
) -> anyhow::Result<()> {
    thread::Builder::new()
        .name("orrery-events".to_owned())
        .spawn(move || {
            for item in receiver {
                if sender.send(wrap(item)).is_err() {
                    break;
                }
            }
        })
        .context("spawning an event forwarder")?;
    Ok(())
}

/// Serve CLI requests on the named pipe, answering each from the app thread.
fn spawn_ipc_server(sender: Sender<AppEvent>) -> anyhow::Result<()> {
    thread::Builder::new()
        .name("orrery-ipc".to_owned())
        .spawn(move || {
            let result = ipc::serve(move |request| dispatch_to_app(&sender, request));
            if let Err(error) = result {
                error!("the IPC server stopped: {error:#}");
            }
        })
        .context("spawning the IPC server")?;
    Ok(())
}

/// Hand `request` to the app thread and wait for its answer.
fn dispatch_to_app(sender: &Sender<AppEvent>, request: Request) -> Response {
    let (respond, response) = mpsc::channel();
    if sender.send(AppEvent::Ipc { request, respond }).is_err() {
        return Response::Error("the Orrery app is shutting down".to_owned());
    }
    response
        .recv_timeout(IPC_REPLY_TIMEOUT)
        .unwrap_or_else(|_| Response::Error("the Orrery app did not answer in time".to_owned()))
}

/// Send a `Tick` into the app every second so the rules are re-evaluated.
fn spawn_rules_poll(sender: Sender<AppEvent>) -> anyhow::Result<()> {
    thread::Builder::new()
        .name("orrery-rules".to_owned())
        .spawn(move || {
            loop {
                thread::sleep(RULES_POLL_INTERVAL);
                if sender.send(AppEvent::Tick).is_err() {
                    break;
                }
            }
        })
        .context("spawning the rules poll")?;
    Ok(())
}

// ---------------------------------------------------------------------------
// The hidden message window
// ---------------------------------------------------------------------------

thread_local! {
    /// State reachable from the hidden message window's procedure, which
    /// always runs on the main thread.
    static DESKTOP_CONTEXT: RefCell<Option<DesktopContext>> = const { RefCell::new(None) };
}

/// What the message window procedure needs: the shell message to react to and
/// the app state to rebuild.
struct DesktopContext {
    taskbar_created: u32,
    state: Rc<RefCell<AppState>>,
}

/// Window procedure of the hidden window: shell broadcasts (Explorer restart
/// via `TaskbarCreated`, display changes) rebuild the wallpaper windows.
unsafe extern "system" fn message_window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DESKTOP_CONTEXT.with(|context| {
        if let Some(context) = context.borrow().as_ref() {
            let taskbar_restarted = context.taskbar_created != 0 && msg == context.taskbar_created;
            if (msg == WM_DISPLAYCHANGE || taskbar_restarted)
                && let Ok(mut state) = context.state.try_borrow_mut()
            {
                state.rebuild_desktop();
            }
        }
    });
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Create a hidden top-level window that receives shell broadcasts. Top-level
/// windows receive `TaskbarCreated`; message-only windows do not.
fn create_message_window(state: Rc<RefCell<AppState>>) -> anyhow::Result<HWND> {
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .context("reading this module's instance handle")?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(message_window_proc),
        hInstance: HINSTANCE(instance.0),
        lpszClassName: w!("OrreryMessages"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = unsafe { GetLastError() };
        if error != ERROR_CLASS_ALREADY_EXISTS {
            return Err(anyhow!(
                "registering the message window class failed: {error:?}"
            ));
        }
    }
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("OrreryMessages"),
            PCWSTR::null(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(HINSTANCE(instance.0)),
            None,
        )
    }
    .context("creating the message window")?;
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    DESKTOP_CONTEXT.with(|context| {
        *context.borrow_mut() = Some(DesktopContext {
            taskbar_created,
            state,
        });
    });
    Ok(hwnd)
}

// ---------------------------------------------------------------------------
// App state and event handling
// ---------------------------------------------------------------------------

/// Everything the app mutates while it runs. It lives on the main thread, so
/// the desktop host and the engines stay on the thread that owns the windows.
struct AppState {
    config: Config,
    library: Library,
    config_path: PathBuf,
    library_path: PathBuf,
    desktop: DesktopHost,
    engines: EngineManager,
    /// The user's manual play/pause choice, which wins over the rules.
    manual: ManualOverride,
    /// The playback decision known to be in effect, so a tick only acts when
    /// it changes.
    playback: PlaybackGate,
}

/// Remembers the playback decision that was applied successfully, so repeated
/// ticks do not repeat it. A decision is only recorded after the engines
/// accepted it, and forgotten whenever the engines' state is replaced (new
/// engines after a desktop rebuild, a freshly loaded wallpaper).
#[derive(Debug, Default)]
struct PlaybackGate {
    applied: Option<PlaybackState>,
}

impl PlaybackGate {
    /// Run `apply` for `decision` unless it is already in effect, recording it
    /// only when `apply` succeeded so a failure is retried.
    fn apply(
        &mut self,
        decision: PlaybackState,
        apply: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        if self.applied == Some(decision) {
            return Ok(());
        }
        apply()?;
        self.applied = Some(decision);
        Ok(())
    }

    /// The decision last applied successfully.
    fn applied(&self) -> Option<PlaybackState> {
        self.applied
    }

    /// Forget the applied decision: the engines were stopped, replaced or
    /// reloaded and no longer match it.
    fn invalidate(&mut self) {
        self.applied = None;
    }
}

impl AppState {
    /// Load the configured wallpaper on every monitor.
    ///
    /// Loading always starts playback, so the playback decision is applied
    /// again afterwards (a paused app must not start playing just because a
    /// wallpaper was (re)loaded on fresh engines).
    fn apply_assignments(&mut self) -> anyhow::Result<()> {
        let assignments = assignments(&self.config, &self.library, self.desktop.monitors());
        let result = self.engines.apply(&assignments);
        self.playback.invalidate();
        self.handle_tick();
        result
    }

    /// Persist the configuration.
    fn save_config(&self) -> anyhow::Result<()> {
        self.config.save_to(&self.config_path)
    }

    /// Persist the library.
    fn save_library(&self) -> anyhow::Result<()> {
        self.library.save_to(&self.library_path)
    }

    /// Re-evaluate the playback rules and pause or resume accordingly.
    fn handle_tick(&mut self) {
        let system = read_system_state();
        let decision = rules::decide(&system, &self.config.rules, self.manual);
        if let Err(error) = self.apply_playback(decision) {
            warn!("applying the playback rules failed: {error:#}");
        }
    }

    /// Apply `decision` unless it is already in effect. Failures are not
    /// recorded, so the next tick retries them.
    fn apply_playback(&mut self, decision: PlaybackState) -> anyhow::Result<()> {
        let engines = &mut self.engines;
        self.playback.apply(decision, || match decision {
            PlaybackState::Paused => engines.pause_all(),
            PlaybackState::Playing => engines.resume_all(),
        })
    }

    /// Pause playback because the user asked for it.
    fn pause(&mut self) -> anyhow::Result<()> {
        self.manual = ManualOverride::ForcePause;
        self.apply_playback(PlaybackState::Paused)
    }

    /// Resume playback because the user asked for it.
    fn resume(&mut self) -> anyhow::Result<()> {
        self.manual = ManualOverride::ForcePlay;
        self.apply_playback(PlaybackState::Playing)
    }

    /// Flip between the manual pause and play overrides.
    fn toggle_pause(&mut self) -> anyhow::Result<()> {
        if self.playback.applied() == Some(PlaybackState::Paused) {
            self.resume()
        } else {
            self.pause()
        }
    }

    /// Switch every bound monitor to the wallpaper after its current one.
    fn next_wallpaper(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.library.walls.is_empty(), "the library is empty");
        let walls = &self.library.walls;
        let mut changed = false;
        for monitor in self.desktop.monitors() {
            let Some(monitor_config) = self.config.monitors.get_mut(&monitor.device) else {
                continue;
            };
            let Some(current) = monitor_config.wallpaper_id.as_deref() else {
                continue;
            };
            let index = walls
                .iter()
                .position(|wall| wall.id == current)
                .map_or(0, |index| (index + 1) % walls.len());
            monitor_config.wallpaper_id = Some(walls[index].id.clone());
            changed = true;
        }
        anyhow::ensure!(changed, "no monitor has a wallpaper to advance from");
        self.save_config()?;
        self.apply_assignments()
    }

    /// Add `path` to the library and show it on one monitor or all of them.
    fn set_wallpaper(&mut self, path: &Path, monitor: Option<&str>) -> anyhow::Result<()> {
        let id = self.library.add(path)?;
        self.save_library()?;
        for device in self.target_devices(monitor) {
            self.config.monitors.entry(device).or_default().wallpaper_id = Some(id.clone());
        }
        self.save_config()?;
        self.apply_assignments()
    }

    /// The monitors a command applies to: one named monitor, or every monitor.
    fn target_devices(&self, monitor: Option<&str>) -> Vec<String> {
        match monitor {
            Some(device) => vec![device.to_owned()],
            None => self
                .desktop
                .monitors()
                .iter()
                .map(|monitor| monitor.device.clone())
                .collect(),
        }
    }

    /// The library as a readable list for the `list` command.
    fn list_wallpapers(&self) -> String {
        if self.library.walls.is_empty() {
            return "the library is empty".to_owned();
        }
        self.library
            .walls
            .iter()
            .map(|wall| format!("{}  {}  {}", wall.id, wall.title, wall.path.display()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Answer one CLI request. Returns the response and whether the app
    /// should shut down after sending it.
    fn handle_request(&mut self, request: Request) -> (Response, bool) {
        match request {
            Request::Pause => (response(self.pause()), false),
            Request::Resume => (response(self.resume()), false),
            Request::Next => (response(self.next_wallpaper()), false),
            Request::Set { path, monitor } => (
                response(self.set_wallpaper(&path, monitor.as_deref())),
                false,
            ),
            Request::List => (Response::Data(self.list_wallpapers()), false),
            Request::Diagnose => (
                Response::Data(format_diagnostics(&collect_diagnostics())),
                false,
            ),
            Request::Quit => (Response::Ok, true),
        }
    }

    /// Apply one tray menu choice. Returns whether the app should quit.
    fn handle_tray(&mut self, action: TrayAction) -> bool {
        let result = match action {
            TrayAction::Pause => self.pause(),
            TrayAction::Resume => self.resume(),
            TrayAction::Next => self.next_wallpaper(),
            // Handled by the event pump, which owns the settings window.
            TrayAction::OpenSettings => Ok(()),
            TrayAction::Quit => return true,
        };
        if let Err(error) = result {
            warn!("a tray action failed: {error:#}");
        }
        false
    }

    /// Apply one action from the settings window.
    fn handle_ui(&mut self, action: UiAction) {
        let result = match action {
            UiAction::Apply {
                wallpaper_id,
                monitor,
            } => self.apply_ui_wallpaper(&wallpaper_id, monitor.as_deref()),
            UiAction::SetRule { rule, value } => self.set_rule(&rule, value),
            UiAction::SetAutostart(enabled) => self.set_autostart(enabled),
            UiAction::SetVolume(volume) => self.set_volume(volume),
            UiAction::TogglePause => self.toggle_pause(),
            UiAction::Next => self.next_wallpaper(),
        };
        if let Err(error) = result {
            warn!("a settings change failed: {error:#}");
        }
    }

    /// Bind an existing library wallpaper to one monitor or all of them.
    fn apply_ui_wallpaper(
        &mut self,
        wallpaper_id: &str,
        monitor: Option<&str>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.library.get(wallpaper_id).is_some(),
            "unknown wallpaper {wallpaper_id}"
        );
        for device in self.target_devices(monitor) {
            self.config.monitors.entry(device).or_default().wallpaper_id =
                Some(wallpaper_id.to_owned());
        }
        self.save_config()?;
        self.apply_assignments()
    }

    /// Update one pause rule. It takes effect on the next tick.
    fn set_rule(&mut self, rule: &str, value: bool) -> anyhow::Result<()> {
        match rule {
            "pause_on_fullscreen" => self.config.rules.pause_on_fullscreen = value,
            "pause_on_battery" => self.config.rules.pause_on_battery = value,
            "pause_on_remote_desktop" => self.config.rules.pause_on_remote_desktop = value,
            other => anyhow::bail!("unknown rule {other}"),
        }
        self.save_config()
    }

    /// Register or unregister the app for autostart at logon.
    fn set_autostart(&mut self, enabled: bool) -> anyhow::Result<()> {
        autostart::set_autostart(enabled)?;
        self.config.general.autostart = enabled;
        self.save_config()
    }

    /// Change the playback volume of every engine.
    fn set_volume(&mut self, volume: u8) -> anyhow::Result<()> {
        self.config.general.volume = volume;
        self.save_config()?;
        self.engines.set_volume_all(volume)
    }

    /// Rebuild the desktop windows after Explorer restarted or a display
    /// changed, then recreate the engines on the new windows.
    fn rebuild_desktop(&mut self) {
        info!("the desktop changed; rebuilding the wallpaper windows");
        if let Err(error) = self.engines.stop_all() {
            warn!("stopping the engines before a rebuild failed: {error:#}");
        }
        // The stopped engines no longer match the cached decision.
        self.playback.invalidate();
        if let Err(error) = self.desktop.rebuild() {
            error!("rebuilding the desktop windows failed: {error:#}");
            return;
        }
        self.engines = create_engines(&exe_dir(), self.desktop.monitors(), &self.config);
        // Reloading the wallpapers re-applies the current playback decision.
        if let Err(error) = self.apply_assignments() {
            warn!("reloading the wallpapers after a rebuild failed: {error:#}");
        }
        let volume = self.config.general.volume;
        if let Err(error) = self.engines.set_volume_all(volume) {
            warn!("setting the volume after a rebuild failed: {error:#}");
        }
    }
}

/// The assignments the config asks for: every monitor bound to a wallpaper
/// that is still in the library.
fn assignments(
    config: &Config,
    library: &Library,
    monitors: &[MonitorInfo],
) -> Vec<crate::engines::Assignment> {
    monitors
        .iter()
        .filter_map(|monitor| {
            let id = config
                .monitors
                .get(&monitor.device)?
                .wallpaper_id
                .as_deref()?;
            let wallpaper = library.get(id)?;
            Some(crate::engines::Assignment {
                monitor: monitor.device.clone(),
                wallpaper: wallpaper.clone(),
            })
        })
        .collect()
}

/// Turn a result into the IPC response for it.
fn response(result: anyhow::Result<()>) -> Response {
    match result {
        Ok(()) => Response::Ok,
        Err(error) => Response::Error(format!("{error:#}")),
    }
}

/// Handle every queued app event on the main thread.
fn pump_events(
    state: &Rc<RefCell<AppState>>,
    events: &Receiver<AppEvent>,
    controller: &UiController,
) {
    while let Ok(event) = events.try_recv() {
        match event {
            AppEvent::Tray(action) => {
                if action == TrayAction::OpenSettings {
                    controller.show();
                    continue;
                }
                if state.borrow_mut().handle_tray(action) {
                    quit(state, controller);
                    break;
                }
            }
            AppEvent::Ipc { request, respond } => {
                let (answer, quit_requested) = state.borrow_mut().handle_request(request);
                let _ = respond.send(answer);
                if quit_requested {
                    quit(state, controller);
                    break;
                }
                refresh_ui(state, controller);
            }
            AppEvent::Ui(action) => {
                state.borrow_mut().handle_ui(action);
                refresh_ui(state, controller);
            }
            AppEvent::Tick => state.borrow_mut().handle_tick(),
        }
    }
}

/// Push the current app state into the settings window.
fn refresh_ui(state: &Rc<RefCell<AppState>>, controller: &UiController) {
    let model = {
        let state = state.borrow();
        ui::model_from(&state.config, &state.library, state.desktop.monitors())
    };
    controller.refresh(&model);
}

/// Shut down: stop the engines and leave the UI event loop.
fn quit(state: &Rc<RefCell<AppState>>, controller: &UiController) {
    if let Err(error) = state.borrow_mut().engines.stop_all() {
        warn!("stopping the engines failed: {error:#}");
    }
    controller.quit();
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::HWND;

    use super::*;
    use crate::config::MonitorConfig;
    use crate::library::{WallpaperEntry, WallpaperKind, WallpaperOrigin};
    use crate::win::system_state::Rect;

    fn diagnostics() -> Diagnostics {
        Diagnostics {
            os: "windows".into(),
            arch: "x86_64".into(),
            monitors: vec![
                "\\\\.\\DISPLAY1 1920x1080 (primary)".into(),
                "\\\\.\\DISPLAY2 1280x720".into(),
            ],
            workerw_found: true,
            mpv_dll: r"C:\app\vendor\mpv\x64\mpv-2.dll".into(),
            webview2: true,
            config_path: r"C:\Users\me\AppData\Roaming\Orrery\config.json".into(),
            state: SystemState {
                fullscreen: true,
                on_battery: true,
                remote_desktop: true,
                foreground_process: Some("game.exe".into()),
            },
        }
    }

    #[test]
    fn diagnostics_show_arch_monitors_mpv_dll_and_system_state() {
        let text = format_diagnostics(&diagnostics());

        assert!(text.contains("x86_64"), "{text}");
        assert!(text.contains("monitors: 2"), "{text}");
        assert!(text.contains(r"C:\app\vendor\mpv\x64\mpv-2.dll"), "{text}");
        assert!(text.contains("battery"), "{text}");
        assert!(text.contains("remote desktop: yes"), "{text}");
        assert!(text.contains("fullscreen: yes"), "{text}");
    }

    #[test]
    fn diagnostics_list_every_monitor() {
        let text = format_diagnostics(&diagnostics());

        assert!(
            text.contains("\\\\.\\DISPLAY1 1920x1080 (primary)"),
            "{text}"
        );
        assert!(text.contains("\\\\.\\DISPLAY2 1280x720"), "{text}");
    }

    #[test]
    fn diagnostics_mark_a_missing_mpv_dll_and_absent_workerw() {
        let diagnostics = Diagnostics {
            workerw_found: false,
            mpv_dll: "missing: mpv-2.dll (64-bit) not found".into(),
            ..diagnostics()
        };

        let text = format_diagnostics(&diagnostics);

        assert!(text.contains("missing: mpv-2.dll"), "{text}");
        assert!(text.contains("workerw: not found"), "{text}");
    }

    #[test]
    fn collected_diagnostics_describe_this_machine() {
        let diagnostics = collect_diagnostics();

        assert_eq!(diagnostics.arch, std::env::consts::ARCH);
        assert_eq!(
            diagnostics.config_path,
            Config::path().display().to_string()
        );
        assert!(!diagnostics.mpv_dll.is_empty());
    }

    fn monitor(device: &str) -> MonitorInfo {
        MonitorInfo {
            device: device.into(),
            rect: Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            primary: true,
            hwnd: HWND(std::ptr::null_mut()),
        }
    }

    fn wallpaper(id: &str) -> WallpaperEntry {
        WallpaperEntry {
            id: id.into(),
            title: id.into(),
            kind: WallpaperKind::Video,
            path: PathBuf::from(format!("{id}.mp4")),
            thumbnail: None,
            origin: WallpaperOrigin::Local,
            sha256: None,
        }
    }

    /// Apply `decision` through `gate`, recording what reached the engines.
    fn apply_recording(
        gate: &mut PlaybackGate,
        decision: PlaybackState,
        applied: &mut Vec<PlaybackState>,
    ) {
        gate.apply(decision, || {
            applied.push(decision);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn a_rebuild_while_paused_applies_pause_again() {
        let mut gate = PlaybackGate::default();
        let mut applied = Vec::new();

        apply_recording(&mut gate, PlaybackState::Paused, &mut applied);
        apply_recording(&mut gate, PlaybackState::Paused, &mut applied);
        assert_eq!(
            applied,
            vec![PlaybackState::Paused],
            "an unchanged decision must not be repeated"
        );

        // The desktop was rebuilt: fresh engines start playing, so the pause
        // decision must be applied to them again.
        gate.invalidate();
        apply_recording(&mut gate, PlaybackState::Paused, &mut applied);
        assert_eq!(applied, vec![PlaybackState::Paused, PlaybackState::Paused]);
    }

    #[test]
    fn a_failed_apply_is_retried() {
        let mut gate = PlaybackGate::default();
        let mut attempts = 0;
        for _ in 0..2 {
            let result = gate.apply(PlaybackState::Paused, || {
                attempts += 1;
                anyhow::bail!("engine failed");
            });
            assert!(result.is_err());
        }

        assert_eq!(attempts, 2, "a failed apply must not be cached");
        assert_eq!(gate.applied(), None);
    }

    #[test]
    fn a_decision_change_is_applied() {
        let mut gate = PlaybackGate::default();
        let mut applied = Vec::new();

        apply_recording(&mut gate, PlaybackState::Paused, &mut applied);
        apply_recording(&mut gate, PlaybackState::Playing, &mut applied);

        assert_eq!(applied, vec![PlaybackState::Paused, PlaybackState::Playing]);
    }

    #[test]
    fn assignments_cover_bound_monitors_and_skip_the_rest() {
        let mut config = Config::default();
        config.monitors.insert(
            "\\\\.\\DISPLAY1".into(),
            MonitorConfig {
                wallpaper_id: Some("a".into()),
            },
        );
        config.monitors.insert(
            "\\\\.\\DISPLAY2".into(),
            MonitorConfig {
                wallpaper_id: Some("gone".into()),
            },
        );
        let library = Library {
            walls: vec![wallpaper("a")],
        };
        let monitors = [monitor("\\\\.\\DISPLAY1"), monitor("\\\\.\\DISPLAY2")];

        let assignments = assignments(&config, &library, &monitors);

        assert_eq!(assignments.len(), 1);
        assert_eq!(assignments[0].monitor, "\\\\.\\DISPLAY1");
        assert_eq!(assignments[0].wallpaper.id, "a");
    }
}
