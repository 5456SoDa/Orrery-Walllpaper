//! The command-line interface: turns `orrery <command>` into a [`Cli`].

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// A parsed command line: an optional command plus the GUI startup flags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    /// The command to run, or `None` to open the GUI.
    pub command: Option<Cli>,
    /// Start hidden in the tray instead of showing the settings window.
    /// Autostart writes this flag into the Run command.
    pub minimized: bool,
}

/// A command given on the command line.
///
/// Running `orrery` without a command opens the GUI instead, which
/// [`Cli::parse_from`] reports as `None` in [`Invocation::command`].
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Cli {
    /// Pause wallpaper playback on every monitor.
    Pause,
    /// Resume wallpaper playback.
    Resume,
    /// Switch to the next wallpaper in the library.
    Next,
    /// List the wallpapers in the library.
    List,
    /// Print diagnostic information.
    Diagnose,
    /// Quit the running instance.
    Quit,
    /// Set the wallpaper, optionally on one monitor only.
    Set {
        /// Wallpaper file to show.
        path: PathBuf,
        /// Monitor device name, e.g. `\\.\DISPLAY2`.
        #[arg(long)]
        monitor: Option<String>,
    },
}

impl Cli {
    /// Parse the process arguments.
    pub fn parse() -> Invocation {
        Self::parse_from(std::env::args_os())
    }

    /// Parse arguments from `itr`. An empty command line is valid and means
    /// "open the GUI".
    pub fn parse_from<I, T>(itr: I) -> Invocation
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let args = Args::parse_from(itr);
        Invocation {
            command: args.command,
            minimized: args.minimized,
        }
    }
}

/// The top-level parser: an optional subcommand, so an empty command line is
/// valid and means "open the GUI".
#[derive(Debug, Parser)]
#[command(
    name = "orrery",
    version,
    about = "A live wallpaper engine for Windows"
)]
struct Args {
    /// Start hidden in the tray instead of showing the settings window.
    #[arg(long)]
    minimized: bool,
    #[command(subcommand)]
    command: Option<Cli>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Invocation {
        Cli::parse_from(args.iter().copied())
    }

    #[test]
    fn pause_parses_to_pause_command() {
        assert_eq!(parse(&["orrery", "pause"]).command, Some(Cli::Pause));
    }

    #[test]
    fn set_parses_path_and_monitor() {
        assert_eq!(
            parse(&[
                "orrery",
                "set",
                r"C:\a b\video.mp4",
                "--monitor",
                r"\\.\DISPLAY2",
            ])
            .command,
            Some(Cli::Set {
                path: PathBuf::from(r"C:\a b\video.mp4"),
                monitor: Some(r"\\.\DISPLAY2".to_owned()),
            })
        );
    }

    #[test]
    fn set_parses_without_monitor() {
        assert_eq!(
            parse(&["orrery", "set", "video.mp4"]).command,
            Some(Cli::Set {
                path: PathBuf::from("video.mp4"),
                monitor: None,
            })
        );
    }

    #[test]
    fn no_arguments_is_gui_mode() {
        let invocation = parse(&["orrery"]);
        assert_eq!(invocation.command, None);
        assert!(!invocation.minimized);
    }

    #[test]
    fn minimized_flag_is_parsed() {
        let invocation = parse(&["orrery", "--minimized"]);
        assert_eq!(invocation.command, None);
        assert!(invocation.minimized);
    }

    #[test]
    fn minimized_flag_works_before_a_command() {
        let invocation = parse(&["orrery", "--minimized", "pause"]);
        assert_eq!(invocation.command, Some(Cli::Pause));
        assert!(invocation.minimized);
    }
}
