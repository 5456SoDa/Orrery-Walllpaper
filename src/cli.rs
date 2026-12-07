//! The command-line interface: turns `orrery <command>` into a [`Cli`].

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// A command given on the command line.
///
/// Running `orrery` without a command opens the GUI instead, which
/// [`Cli::parse_from`] reports as `None`.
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
    /// Parse the process arguments. `None` means no command was given, so the
    /// caller should open the GUI.
    pub fn parse() -> Option<Self> {
        Self::parse_from(std::env::args_os())
    }

    /// Parse arguments from `itr`. `None` means no command was given.
    pub fn parse_from<I, T>(itr: I) -> Option<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        Args::parse_from(itr).command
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
    #[command(subcommand)]
    command: Option<Cli>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Option<Cli> {
        Cli::parse_from(args.iter().copied())
    }

    #[test]
    fn pause_parses_to_pause_command() {
        assert_eq!(parse(&["orrery", "pause"]), Some(Cli::Pause));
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
            ]),
            Some(Cli::Set {
                path: PathBuf::from(r"C:\a b\video.mp4"),
                monitor: Some(r"\\.\DISPLAY2".to_owned()),
            })
        );
    }

    #[test]
    fn set_parses_without_monitor() {
        assert_eq!(
            parse(&["orrery", "set", "video.mp4"]),
            Some(Cli::Set {
                path: PathBuf::from("video.mp4"),
                monitor: None,
            })
        );
    }

    #[test]
    fn no_arguments_is_gui_mode() {
        assert_eq!(parse(&["orrery"]), None);
    }
}
