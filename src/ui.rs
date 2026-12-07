//! Settings UI: maps the app's state into a view model for the Slint window
//! and forwards the user's choices back to the app as [`UiAction`] values.

use std::sync::mpsc::Sender;
use std::time::Duration;

use slint::ComponentHandle;

use crate::config::Config;
use crate::library::{Library, WallpaperKind};
use crate::win::desktop::MonitorInfo;

slint::include_modules!();

/// Title shown for a monitor that has no wallpaper assigned.
const NO_WALLPAPER: &str = "None";

/// Loudest volume the engine accepts, as a percentage.
const MAX_VOLUME: u8 = 100;

/// How often the app gets to handle its events while the UI event loop runs.
const PUMP_INTERVAL: Duration = Duration::from_millis(50);

/// A wallpaper as shown in the library tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiWallpaper {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub thumbnail_path: String,
}

/// A monitor as shown in the monitors tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiMonitor {
    pub device: String,
    pub primary: bool,
    pub wallpaper_title: String,
}

/// The rule flags as shown in the settings tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiRules {
    pub pause_on_fullscreen: bool,
    pub pause_on_battery: bool,
    pub pause_on_remote_desktop: bool,
}

/// Everything the UI needs to render.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UiModel {
    pub walls: Vec<UiWallpaper>,
    pub monitors: Vec<UiMonitor>,
    pub rules: UiRules,
    pub autostart: bool,
    pub volume: u8,
}

/// A choice the user made in the UI, sent back to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Apply {
        wallpaper_id: String,
        monitor: Option<String>,
    },
    SetRule {
        rule: String,
        value: bool,
    },
    SetAutostart(bool),
    SetVolume(u8),
    TogglePause,
    Next,
}

/// Controls the settings window from the app while the UI event loop runs.
#[derive(Clone)]
pub struct UiController {
    window: slint::Weak<AppWindow>,
}

impl UiController {
    /// Show the settings window, e.g. from the tray menu.
    pub fn show(&self) {
        if let Some(window) = self.window.upgrade() {
            let _ = window.show();
        }
    }

    /// Update the window's contents from `model`.
    pub fn refresh(&self, model: &UiModel) {
        if let Some(window) = self.window.upgrade() {
            set_model(&window, model);
        }
    }

    /// Stop the event loop; `run_ui` returns afterwards.
    pub fn quit(&self) {
        let _ = slint::quit_event_loop();
    }
}

/// Build the UI view model from the current app state.
pub fn model_from(config: &Config, library: &Library, monitors: &[MonitorInfo]) -> UiModel {
    UiModel {
        walls: library
            .walls
            .iter()
            .map(|wall| UiWallpaper {
                id: wall.id.clone(),
                title: wall.title.clone(),
                kind_label: kind_label(wall.kind).to_owned(),
                thumbnail_path: wall
                    .thumbnail
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
            .collect(),
        monitors: monitors
            .iter()
            .map(|monitor| UiMonitor {
                device: monitor.device.clone(),
                primary: monitor.primary,
                wallpaper_title: monitor_wallpaper_title(config, library, &monitor.device),
            })
            .collect(),
        rules: UiRules {
            pause_on_fullscreen: config.rules.pause_on_fullscreen,
            pause_on_battery: config.rules.pause_on_battery,
            pause_on_remote_desktop: config.rules.pause_on_remote_desktop,
        },
        autostart: config.general.autostart,
        volume: config.general.volume,
    }
}

/// English label for a wallpaper kind, shown in the library tab.
fn kind_label(kind: WallpaperKind) -> &'static str {
    match kind {
        WallpaperKind::Video => "Video",
        WallpaperKind::Web => "Web",
    }
}

/// Title of the wallpaper assigned to `device`, or [`NO_WALLPAPER`].
fn monitor_wallpaper_title(config: &Config, library: &Library, device: &str) -> String {
    config
        .monitors
        .get(device)
        .and_then(|monitor| monitor.wallpaper_id.as_deref())
        .and_then(|id| library.get(id))
        .map(|wall| wall.title.clone())
        .unwrap_or_else(|| NO_WALLPAPER.to_owned())
}

/// Show the settings window and forward its callbacks to `actions`.
///
/// Runs the Slint event loop, so this blocks until [`UiController::quit`] is
/// called; `pump` is invoked every [`PUMP_INTERVAL`] on this thread so the app
/// can handle its own events while the loop runs. When `minimized` is set the
/// window stays hidden until [`UiController::show`].
pub fn run_ui(
    model: UiModel,
    actions: Sender<UiAction>,
    minimized: bool,
    pump: impl FnMut(&UiController) + 'static,
) -> anyhow::Result<()> {
    let window = AppWindow::new()?;
    set_model(&window, &model);

    let sender = actions.clone();
    window.on_apply(move |wallpaper_id, monitor| {
        let _ = sender.send(UiAction::Apply {
            wallpaper_id: wallpaper_id.to_string(),
            monitor: (!monitor.is_empty()).then(|| monitor.to_string()),
        });
    });

    let sender = actions.clone();
    window.on_set_rule(move |rule, value| {
        let _ = sender.send(UiAction::SetRule {
            rule: rule.to_string(),
            value,
        });
    });

    let sender = actions.clone();
    window.on_set_autostart(move |value| {
        let _ = sender.send(UiAction::SetAutostart(value));
    });

    let sender = actions.clone();
    window.on_set_volume(move |value| {
        let _ = sender.send(UiAction::SetVolume(
            value.round().clamp(0.0, f32::from(MAX_VOLUME)) as u8,
        ));
    });

    let sender = actions.clone();
    window.on_toggle_pause(move || {
        let _ = sender.send(UiAction::TogglePause);
    });

    let sender = actions;
    window.on_next(move || {
        let _ = sender.send(UiAction::Next);
    });

    let controller = UiController {
        window: window.as_weak(),
    };
    // Closing the settings window only hides it: the wallpaper, the tray and
    // the rules must keep running until the user quits from the tray.
    window
        .window()
        .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    let timer = slint::Timer::default();
    let mut pump = pump;
    {
        let controller = controller.clone();
        timer.start(slint::TimerMode::Repeated, PUMP_INTERVAL, move || {
            pump(&controller);
        });
    }

    if !minimized {
        window
            .show()
            .map_err(|error| anyhow::anyhow!("showing the settings window failed: {error}"))?;
    }
    // Daemon style: hiding the last window (the settings window) must not
    // stop the event loop; only `UiController::quit` does.
    slint::run_event_loop_until_quit()
        .map_err(|error| anyhow::anyhow!("the UI event loop failed: {error}"))?;
    Ok(())
}

/// Fill the window's properties from `model`.
fn set_model(window: &AppWindow, model: &UiModel) {
    let walls: Vec<WallpaperView> = model
        .walls
        .iter()
        .map(|wall| WallpaperView {
            id: wall.id.as_str().into(),
            title: wall.title.as_str().into(),
            kind_label: wall.kind_label.as_str().into(),
            thumbnail: load_thumbnail(&wall.thumbnail_path),
        })
        .collect();
    let wall_titles: Vec<slint::SharedString> = model
        .walls
        .iter()
        .map(|wall| wall.title.as_str().into())
        .collect();
    let monitors: Vec<MonitorView> = model
        .monitors
        .iter()
        .map(|monitor| MonitorView {
            device: monitor.device.as_str().into(),
            primary: monitor.primary,
            wallpaper_title: monitor.wallpaper_title.as_str().into(),
        })
        .collect();

    window.set_walls(slint::ModelRc::new(slint::VecModel::from(walls)));
    window.set_wall_titles(slint::ModelRc::new(slint::VecModel::from(wall_titles)));
    window.set_monitors(slint::ModelRc::new(slint::VecModel::from(monitors)));
    window.set_pause_on_fullscreen(model.rules.pause_on_fullscreen);
    window.set_pause_on_battery(model.rules.pause_on_battery);
    window.set_pause_on_remote_desktop(model.rules.pause_on_remote_desktop);
    window.set_autostart(model.autostart);
    window.set_volume(f32::from(model.volume.min(MAX_VOLUME)));
}

/// Load a wallpaper thumbnail for the library grid; a missing or unreadable
/// file simply shows no image.
fn load_thumbnail(path: &str) -> slint::Image {
    if path.is_empty() {
        return slint::Image::default();
    }
    slint::Image::load_from_path(std::path::Path::new(path)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use windows::Win32::Foundation::HWND;

    use super::*;
    use crate::config::{MonitorConfig, RulesConfig};
    use crate::library::{WallpaperEntry, WallpaperKind, WallpaperOrigin};
    use crate::win::system_state::Rect;

    const DISPLAY1: &str = "\\\\.\\DISPLAY1";

    fn monitor(device: &str, primary: bool) -> MonitorInfo {
        MonitorInfo {
            device: device.into(),
            rect: Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            primary,
            hwnd: HWND(std::ptr::null_mut()),
        }
    }

    fn wallpaper(id: &str, title: &str, kind: WallpaperKind) -> WallpaperEntry {
        WallpaperEntry {
            id: id.into(),
            title: title.into(),
            kind,
            path: PathBuf::from(format!("{id}.mp4")),
            thumbnail: None,
            origin: WallpaperOrigin::Local,
            sha256: None,
        }
    }

    fn library_with(walls: Vec<WallpaperEntry>) -> Library {
        Library { walls }
    }

    fn config_bound_to(wallpaper_id: Option<&str>) -> Config {
        let mut config = Config::default();
        config.monitors.insert(
            DISPLAY1.into(),
            MonitorConfig {
                wallpaper_id: wallpaper_id.map(Into::into),
            },
        );
        config
    }

    #[test]
    fn monitor_shows_the_bound_wallpapers_title() {
        let config = config_bound_to(Some("a"));
        let library = library_with(vec![wallpaper("a", "Rain", WallpaperKind::Video)]);
        let model = model_from(&config, &library, &[monitor(DISPLAY1, true)]);
        assert_eq!(model.monitors.len(), 1);
        assert_eq!(model.monitors[0].wallpaper_title, "Rain");
    }

    #[test]
    fn monitor_bound_to_a_missing_wallpaper_shows_none() {
        let config = config_bound_to(Some("gone"));
        let library = library_with(vec![wallpaper("a", "Rain", WallpaperKind::Video)]);
        let model = model_from(&config, &library, &[monitor(DISPLAY1, true)]);
        assert_eq!(model.monitors[0].wallpaper_title, NO_WALLPAPER);
    }

    #[test]
    fn monitor_without_a_binding_shows_none() {
        let config = Config::default();
        let model = model_from(&config, &Library::default(), &[monitor(DISPLAY1, false)]);
        assert_eq!(model.monitors[0].wallpaper_title, NO_WALLPAPER);
    }

    #[test]
    fn monitor_keeps_device_and_primary_flag() {
        let model = model_from(
            &Config::default(),
            &Library::default(),
            &[monitor(DISPLAY1, true), monitor("\\\\.\\DISPLAY2", false)],
        );
        assert_eq!(model.monitors[0].device, DISPLAY1);
        assert!(model.monitors[0].primary);
        assert_eq!(model.monitors[1].device, "\\\\.\\DISPLAY2");
        assert!(!model.monitors[1].primary);
    }

    #[test]
    fn rules_flags_are_copied() {
        let config = Config {
            rules: RulesConfig {
                pause_on_fullscreen: false,
                pause_on_battery: true,
                pause_on_remote_desktop: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let model = model_from(&config, &Library::default(), &[]);
        assert_eq!(
            model.rules,
            UiRules {
                pause_on_fullscreen: false,
                pause_on_battery: true,
                pause_on_remote_desktop: false,
            }
        );
    }

    #[test]
    fn general_settings_are_copied() {
        let mut config = Config::default();
        config.general.autostart = true;
        config.general.volume = 42;
        let model = model_from(&config, &Library::default(), &[]);
        assert!(model.autostart);
        assert_eq!(model.volume, 42);
    }

    #[test]
    fn library_entries_become_wallpapers_with_kind_and_thumbnail() {
        let mut entry = wallpaper("a", "Rain", WallpaperKind::Web);
        entry.thumbnail = Some(PathBuf::from("thumbs/rain.png"));
        let library = library_with(vec![entry]);
        let model = model_from(&Config::default(), &library, &[]);
        assert_eq!(
            model.walls,
            vec![UiWallpaper {
                id: "a".into(),
                title: "Rain".into(),
                kind_label: "Web".into(),
                thumbnail_path: "thumbs/rain.png".into(),
            }]
        );
    }

    #[test]
    fn wallpaper_without_a_thumbnail_has_an_empty_thumbnail_path() {
        let library = library_with(vec![wallpaper("a", "Rain", WallpaperKind::Video)]);
        let model = model_from(&Config::default(), &library, &[]);
        assert_eq!(model.walls[0].thumbnail_path, "");
        assert_eq!(model.walls[0].kind_label, "Video");
    }
}
