use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Context;

use orrery::cli::Cli;
use orrery::ipc::{self, Request, Response};

/// How long a freshly started instance gets to start serving requests.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

fn main() -> anyhow::Result<()> {
    let Some(command) = Cli::parse() else {
        // No command: open the GUI.
        return orrery::run();
    };

    let request = match command {
        Cli::Pause => Request::Pause,
        Cli::Resume => Request::Resume,
        Cli::Next => Request::Next,
        Cli::List => Request::List,
        Cli::Diagnose => Request::Diagnose,
        Cli::Quit => Request::Quit,
        Cli::Set { path, monitor } => Request::Set { path, monitor },
    };

    match send_with_autostart(&request).context("talking to the running Orrery instance")? {
        Response::Ok => Ok(()),
        Response::Data(data) => {
            println!("{data}");
            Ok(())
        }
        Response::Error(error) => anyhow::bail!(error),
    }
}

/// Send `request`, starting the app first when no instance is running.
fn send_with_autostart(request: &Request) -> anyhow::Result<Response> {
    match ipc::send_request(request) {
        Ok(response) => Ok(response),
        Err(error) if should_autostart(request) => {
            start_app().context("starting the Orrery app")?;
            ipc::send_request_when_serving(ipc::PIPE_NAME, request, STARTUP_TIMEOUT).with_context(
                || {
                    format!(
                        "the Orrery app did not answer after starting (initial error: {error:#})"
                    )
                },
            )
        }
        Err(error) => Err(error),
    }
}

/// Whether a failed request should start the app. `quit` is excluded: with no
/// instance running there is nothing to quit, so it just reports the failure.
fn should_autostart(request: &Request) -> bool {
    !matches!(request, Request::Quit)
}

/// Start this executable in GUI mode, without a command line.
fn start_app() -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("locating the Orrery executable")?;
    spawn_gui(&exe)
}

/// Start `exe` in GUI mode. Separated from [`start_app`] so tests can supply a
/// path without launching the real app.
fn spawn_gui(exe: &Path) -> anyhow::Result<()> {
    Command::new(exe)
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_except_quit_starts_the_app() {
        for request in [
            Request::Pause,
            Request::Resume,
            Request::Next,
            Request::List,
            Request::Diagnose,
            Request::Set {
                path: "video.mp4".into(),
                monitor: None,
            },
        ] {
            assert!(
                should_autostart(&request),
                "{request:?} should start the app"
            );
        }
        assert!(!should_autostart(&Request::Quit));
    }

    #[test]
    fn spawning_a_missing_executable_is_reported_with_its_path() {
        let exe = Path::new(r"C:\orrery-does-not-exist\orrery.exe");
        let error = spawn_gui(exe).unwrap_err();
        assert!(format!("{error:#}").contains("orrery.exe"));
    }
}
