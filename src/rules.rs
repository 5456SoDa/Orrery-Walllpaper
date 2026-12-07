//! Playback rules: decides whether wallpaper playback should run given the
//! current system state, the user's rules and a manual override.

use crate::config::{RuleAction, RulesConfig};

/// A snapshot of the system conditions the rules can react to.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SystemState {
    /// A fullscreen window is in the foreground.
    pub fullscreen: bool,
    /// The machine is running on battery power.
    pub on_battery: bool,
    /// The session is a Remote Desktop session.
    pub remote_desktop: bool,
    /// Executable name of the foreground window's process, e.g. `game.exe`.
    pub foreground_process: Option<String>,
}

/// A manual play/pause choice made by the user, which wins over all rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualOverride {
    None,
    ForcePlay,
    ForcePause,
}

/// The resulting playback decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Playing,
    Paused,
}

/// Decide whether playback should play or pause.
///
/// Precedence, highest first:
/// 1. the manual override,
/// 2. the first per-app rule whose process matches the foreground process
///    (case-insensitive),
/// 3. the enabled pause conditions: fullscreen, battery, remote desktop.
pub fn decide(state: &SystemState, rules: &RulesConfig, manual: ManualOverride) -> PlaybackState {
    match manual {
        ManualOverride::ForcePlay => return PlaybackState::Playing,
        ManualOverride::ForcePause => return PlaybackState::Paused,
        ManualOverride::None => {}
    }

    let matching_rule = state.foreground_process.as_deref().and_then(|process| {
        rules
            .per_app
            .iter()
            .find(|rule| rule.process.eq_ignore_ascii_case(process))
    });
    if let Some(rule) = matching_rule {
        return match rule.action {
            RuleAction::Play => PlaybackState::Playing,
            RuleAction::Pause => PlaybackState::Paused,
        };
    }

    let should_pause = (rules.pause_on_fullscreen && state.fullscreen)
        || (rules.pause_on_battery && state.on_battery)
        || (rules.pause_on_remote_desktop && state.remote_desktop);
    if should_pause {
        PlaybackState::Paused
    } else {
        PlaybackState::Playing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{PerAppRule, RuleAction};

    #[test]
    fn fullscreen_pauses() {
        let state = SystemState {
            fullscreen: true,
            ..Default::default()
        };
        assert_eq!(
            decide(&state, &RulesConfig::default(), ManualOverride::None),
            PlaybackState::Paused
        );
    }

    #[test]
    fn battery_pauses_only_when_enabled() {
        let state = SystemState {
            on_battery: true,
            ..Default::default()
        };
        let mut rules = RulesConfig {
            pause_on_battery: false,
            ..Default::default()
        };
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Playing
        );
        rules.pause_on_battery = true;
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Paused
        );
    }

    #[test]
    fn per_app_play_rule_overrides_fullscreen() {
        let state = SystemState {
            fullscreen: true,
            foreground_process: Some("Game.exe".into()),
            ..Default::default()
        };
        let mut rules = RulesConfig::default();
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Play,
        });
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Playing
        );
    }

    #[test]
    fn manual_override_wins_everything() {
        let state = SystemState {
            fullscreen: true,
            ..Default::default()
        };
        assert_eq!(
            decide(&state, &RulesConfig::default(), ManualOverride::ForcePlay),
            PlaybackState::Playing
        );
    }

    #[test]
    fn remote_desktop_pauses() {
        let state = SystemState {
            remote_desktop: true,
            ..Default::default()
        };
        assert_eq!(
            decide(&state, &RulesConfig::default(), ManualOverride::None),
            PlaybackState::Paused
        );
    }

    #[test]
    fn first_matching_per_app_rule_wins() {
        let state = SystemState {
            foreground_process: Some("game.exe".into()),
            ..Default::default()
        };
        let mut rules = RulesConfig::default();
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Pause,
        });
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Play,
        });
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Paused
        );

        rules.per_app.swap(0, 1);
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Playing
        );
    }

    #[test]
    fn per_app_process_match_is_case_insensitive() {
        let state = SystemState {
            foreground_process: Some("GaMe.ExE".into()),
            ..Default::default()
        };
        let mut rules = RulesConfig::default();
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Pause,
        });
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Paused
        );
    }

    #[test]
    fn unmatched_per_app_rule_falls_back_to_pause_conditions() {
        let state = SystemState {
            fullscreen: true,
            foreground_process: Some("browser.exe".into()),
            ..Default::default()
        };
        let mut rules = RulesConfig::default();
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Play,
        });
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Paused
        );
    }

    #[test]
    fn manual_force_pause_beats_per_app_play_rule() {
        let state = SystemState {
            foreground_process: Some("game.exe".into()),
            ..Default::default()
        };
        let mut rules = RulesConfig::default();
        rules.per_app.push(PerAppRule {
            process: "game.exe".into(),
            action: RuleAction::Play,
        });
        assert_eq!(
            decide(&state, &rules, ManualOverride::ForcePause),
            PlaybackState::Paused
        );
    }

    #[test]
    fn disabled_pause_conditions_do_not_pause() {
        let state = SystemState {
            fullscreen: true,
            remote_desktop: true,
            ..Default::default()
        };
        let rules = RulesConfig {
            pause_on_fullscreen: false,
            pause_on_remote_desktop: false,
            ..Default::default()
        };
        assert_eq!(
            decide(&state, &rules, ManualOverride::None),
            PlaybackState::Playing
        );
    }
}
