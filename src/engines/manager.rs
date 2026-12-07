//! Per-monitor engine management: applies wallpaper assignments and fans
//! pause/resume/stop out to every engine.

use std::collections::BTreeMap;

use anyhow::anyhow;

use crate::library::WallpaperEntry;

use super::{Engine, EngineState};

/// One monitor's desired wallpaper.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub monitor: String,
    pub wallpaper: WallpaperEntry,
}

/// Owns one engine per monitor and drives their lifecycle.
pub struct EngineManager {
    engines: BTreeMap<String, Box<dyn Engine>>,
    /// Id of the wallpaper currently loaded on each monitor.
    current: BTreeMap<String, String>,
}

impl EngineManager {
    pub fn new(engines: BTreeMap<String, Box<dyn Engine>>) -> Self {
        Self {
            engines,
            current: BTreeMap::new(),
        }
    }

    /// Apply `assignments`, loading changed wallpapers and stopping replaced
    /// ones first. Every monitor is attempted even if one fails; the errors
    /// are aggregated into a single result.
    pub fn apply(&mut self, assignments: &[Assignment]) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for assignment in assignments {
            let monitor = &assignment.monitor;
            let Some(engine) = self.engines.get_mut(monitor) else {
                errors.push(anyhow!("no engine for monitor {monitor}"));
                continue;
            };
            if self.current.get(monitor) == Some(&assignment.wallpaper.id) {
                continue;
            }

            if engine.state() != EngineState::Idle
                && let Err(error) = engine.stop()
            {
                errors.push(error.context(format!("stopping engine on monitor {monitor}")));
            }

            match engine.load(&assignment.wallpaper) {
                Ok(()) => {
                    self.current
                        .insert(monitor.clone(), assignment.wallpaper.id.clone());
                }
                Err(error) => {
                    // Nothing is loaded on this monitor now; retry next time.
                    self.current.remove(monitor);
                    errors.push(error.context(format!("loading wallpaper on monitor {monitor}")));
                }
            }
        }
        aggregate(errors)
    }

    /// Pause every playing engine.
    pub fn pause_all(&mut self) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for (monitor, engine) in &mut self.engines {
            if engine.state() == EngineState::Playing
                && let Err(error) = engine.pause()
            {
                errors.push(error.context(format!("pausing engine on monitor {monitor}")));
            }
        }
        aggregate(errors)
    }

    /// Resume every paused engine.
    pub fn resume_all(&mut self) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for (monitor, engine) in &mut self.engines {
            if engine.state() == EngineState::Paused
                && let Err(error) = engine.resume()
            {
                errors.push(error.context(format!("resuming engine on monitor {monitor}")));
            }
        }
        aggregate(errors)
    }

    /// Stop every active engine, unloading their wallpapers.
    pub fn stop_all(&mut self) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for (monitor, engine) in &mut self.engines {
            if engine.state() != EngineState::Idle
                && let Err(error) = engine.stop()
            {
                errors.push(error.context(format!("stopping engine on monitor {monitor}")));
            }
        }
        // Nothing is intentionally loaded anymore, even if a stop failed: a
        // later apply must load again rather than trust stale bookkeeping.
        self.current.clear();
        aggregate(errors)
    }

    /// Set the volume of every engine.
    pub fn set_volume_all(&mut self, volume: u8) -> anyhow::Result<()> {
        let mut errors = Vec::new();
        for (monitor, engine) in &mut self.engines {
            if let Err(error) = engine.set_volume(volume) {
                errors.push(error.context(format!("setting the volume on monitor {monitor}")));
            }
        }
        aggregate(errors)
    }
}

/// Combine per-monitor errors into one result, keeping the full text of each.
fn aggregate(errors: Vec<anyhow::Error>) -> anyhow::Result<()> {
    match errors.len() {
        0 => Ok(()),
        1 => Err(errors.into_iter().next().expect("exactly one error")),
        _ => {
            let messages: Vec<String> = errors.iter().map(|error| format!("{error:#}")).collect();
            Err(anyhow!(messages.join("; ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::rc::Rc;

    use super::*;
    use crate::library::{WallpaperKind, WallpaperOrigin};

    /// Shared record of engine calls, inspectable after the engine is boxed.
    #[derive(Clone, Default)]
    struct CallLog(Rc<RefCell<Vec<String>>>);

    impl CallLog {
        fn record(&self, call: impl Into<String>) {
            self.0.borrow_mut().push(call.into());
        }

        fn calls(&self) -> Vec<String> {
            self.0.borrow().clone()
        }
    }

    struct MockEngine {
        calls: CallLog,
        state: EngineState,
        fail_on_load: bool,
    }

    impl MockEngine {
        fn new(calls: &CallLog) -> Self {
            Self {
                calls: calls.clone(),
                state: EngineState::Idle,
                fail_on_load: false,
            }
        }

        fn failing_on_load(calls: &CallLog) -> Self {
            Self {
                fail_on_load: true,
                ..Self::new(calls)
            }
        }
    }

    impl Engine for MockEngine {
        fn load(&mut self, wallpaper: &WallpaperEntry) -> anyhow::Result<()> {
            self.calls.record(format!("load:{}", wallpaper.title));
            if self.fail_on_load {
                anyhow::bail!("mock load failure");
            }
            self.state = EngineState::Playing;
            Ok(())
        }

        fn pause(&mut self) -> anyhow::Result<()> {
            self.calls.record("pause");
            self.state = EngineState::Paused;
            Ok(())
        }

        fn resume(&mut self) -> anyhow::Result<()> {
            self.calls.record("resume");
            self.state = EngineState::Playing;
            Ok(())
        }

        fn stop(&mut self) -> anyhow::Result<()> {
            self.calls.record("stop");
            self.state = EngineState::Idle;
            Ok(())
        }

        fn set_volume(&mut self, volume: u8) -> anyhow::Result<()> {
            self.calls.record(format!("volume:{volume}"));
            Ok(())
        }

        fn state(&self) -> EngineState {
            self.state
        }
    }

    fn wallpaper(title: &str) -> WallpaperEntry {
        WallpaperEntry {
            id: title.into(),
            title: title.into(),
            kind: WallpaperKind::Video,
            path: PathBuf::from(format!("{title}.mp4")),
            thumbnail: None,
            origin: WallpaperOrigin::Local,
            sha256: None,
        }
    }

    fn assignment(monitor: &str, title: &str) -> Assignment {
        Assignment {
            monitor: monitor.into(),
            wallpaper: wallpaper(title),
        }
    }

    fn single_monitor_manager() -> (EngineManager, CallLog) {
        let calls = CallLog::default();
        let mut engines: BTreeMap<String, Box<dyn Engine>> = BTreeMap::new();
        engines.insert("main".into(), Box::new(MockEngine::new(&calls)));
        (EngineManager::new(engines), calls)
    }

    fn two_monitor_manager() -> (EngineManager, CallLog, CallLog) {
        let left = CallLog::default();
        let right = CallLog::default();
        let mut engines: BTreeMap<String, Box<dyn Engine>> = BTreeMap::new();
        engines.insert("left".into(), Box::new(MockEngine::new(&left)));
        engines.insert("right".into(), Box::new(MockEngine::new(&right)));
        (EngineManager::new(engines), left, right)
    }

    #[test]
    fn apply_loads_wallpaper_on_each_monitor() {
        let (mut manager, left, right) = two_monitor_manager();

        manager
            .apply(&[assignment("left", "a"), assignment("right", "b")])
            .unwrap();

        assert_eq!(left.calls(), vec!["load:a".to_string()]);
        assert_eq!(right.calls(), vec!["load:b".to_string()]);
    }

    #[test]
    fn reapply_same_wallpaper_does_not_reload() {
        let (mut manager, calls) = single_monitor_manager();
        let assignments = [assignment("main", "a")];

        manager.apply(&assignments).unwrap();
        manager.apply(&assignments).unwrap();

        assert_eq!(calls.calls(), vec!["load:a".to_string()]);
    }

    #[test]
    fn changing_wallpaper_stops_old_engine_first() {
        let (mut manager, calls) = single_monitor_manager();

        manager.apply(&[assignment("main", "a")]).unwrap();
        manager.apply(&[assignment("main", "b")]).unwrap();

        assert_eq!(
            calls.calls(),
            vec![
                "load:a".to_string(),
                "stop".to_string(),
                "load:b".to_string()
            ]
        );
    }

    #[test]
    fn pause_all_pauses_only_playing() {
        let (mut manager, left, right) = two_monitor_manager();
        manager.apply(&[assignment("left", "a")]).unwrap();

        manager.pause_all().unwrap();

        assert_eq!(
            left.calls(),
            vec!["load:a".to_string(), "pause".to_string()]
        );
        assert!(right.calls().is_empty());
    }

    #[test]
    fn resume_all_resumes_only_paused() {
        let (mut manager, left, right) = two_monitor_manager();
        manager.apply(&[assignment("left", "a")]).unwrap();
        manager.pause_all().unwrap();

        manager.resume_all().unwrap();

        assert_eq!(
            left.calls(),
            vec![
                "load:a".to_string(),
                "pause".to_string(),
                "resume".to_string()
            ]
        );
        assert!(right.calls().is_empty());
    }

    #[test]
    fn stop_all_stops_active_engines_and_allows_reload() {
        let (mut manager, left, right) = two_monitor_manager();
        manager.apply(&[assignment("left", "a")]).unwrap();

        manager.stop_all().unwrap();

        assert_eq!(left.calls(), vec!["load:a".to_string(), "stop".to_string()]);
        assert!(right.calls().is_empty());

        // Nothing is loaded anymore, so the same wallpaper must load again.
        manager.apply(&[assignment("left", "a")]).unwrap();
        assert_eq!(
            left.calls(),
            vec![
                "load:a".to_string(),
                "stop".to_string(),
                "load:a".to_string()
            ]
        );
    }

    #[test]
    fn set_volume_all_reaches_every_engine() {
        let (mut manager, left, right) = two_monitor_manager();

        manager.set_volume_all(40).unwrap();

        assert_eq!(left.calls(), vec!["volume:40".to_string()]);
        assert_eq!(right.calls(), vec!["volume:40".to_string()]);
    }

    #[test]
    fn one_engine_failure_does_not_block_others() {
        let left = CallLog::default();
        let right = CallLog::default();
        let mut engines: BTreeMap<String, Box<dyn Engine>> = BTreeMap::new();
        engines.insert("left".into(), Box::new(MockEngine::failing_on_load(&left)));
        engines.insert("right".into(), Box::new(MockEngine::new(&right)));
        let mut manager = EngineManager::new(engines);

        let result = manager.apply(&[assignment("left", "a"), assignment("right", "b")]);

        assert!(result.is_err());
        assert_eq!(left.calls(), vec!["load:a".to_string()]);
        assert_eq!(right.calls(), vec!["load:b".to_string()]);
    }
}
