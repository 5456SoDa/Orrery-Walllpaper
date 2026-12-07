// Release builds are GUI executables: no console window opens next to the
// tray app. CLI subcommands borrow the terminal they were started from.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Context;

use orrery::cli::Cli;
use orrery::ipc::{self, Request, Response};

/// How long a freshly started instance gets to start serving requests.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

fn main() -> anyhow::Result<()> {
    // Before any window or monitor call: otherwise the desktop windows are
    // created with virtualized (DPI-unaware) coordinates.
    #[cfg(windows)]
    orrery::win::set_process_dpi_awareness();

    let invocation = Cli::parse();
    let Some(command) = invocation.command else {
        // No command: open the GUI, hidden in the tray when autostart asks.
        return orrery::run(invocation.minimized);
    };
    // A GUI-subsystem release build has no console of its own; attach to the
    // terminal that ran the command so its output is visible.
    attach_parent_console();

    let request = match command {
        // Diagnostics never start the app just to answer: see `diagnose`.
        Cli::Diagnose => return diagnose(),
        Cli::Pause => Request::Pause,
        Cli::Resume => Request::Resume,
        Cli::Next => Request::Next,
        Cli::List => Request::List,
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

/// Attach to the terminal that started this process so CLI output is visible.
///
/// Release builds use the `windows` subsystem and have no console of their
/// own, so `println!` would go nowhere when the command is run from a
/// terminal. Debug builds already have a console and do nothing here.
#[cfg(all(windows, not(debug_assertions)))]
fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    // SAFETY: no pointers cross the FFI boundary. Failure means there is no
    // parent console (or one is already attached), which is fine.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(all(windows, not(debug_assertions))))]
fn attach_parent_console() {}

/// Print diagnostics: from the running instance when there is one, otherwise
/// straight from this machine. Never starts the app.
#[cfg(windows)]
fn diagnose() -> anyhow::Result<()> {
    match ipc::send_request(&Request::Diagnose) {
        Ok(Response::Data(text)) => println!("{text}"),
        Ok(Response::Ok) => {}
        Ok(Response::Error(error)) => anyhow::bail!(error),
        // No instance is running: the local environment is all there is.
        Err(_) => println!(
            "{}",
            orrery::app::format_diagnostics(&orrery::app::collect_diagnostics())
        ),
    }
    Ok(())
}

#[cfg(not(windows))]
fn diagnose() -> anyhow::Result<()> {
    anyhow::bail!("diagnostics are only available on Windows")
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

/// Whether a failed request should start the app. `quit` is excluded because
/// with no instance running there is nothing to quit, and `diagnose` is
/// answered locally instead of starting a whole app.
fn should_autostart(request: &Request) -> bool {
    !matches!(request, Request::Quit | Request::Diagnose)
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
    fn commands_that_need_the_app_start_it() {
        for request in [
            Request::Pause,
            Request::Resume,
            Request::Next,
            Request::List,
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
        assert!(!should_autostart(&Request::Diagnose));
    }

    #[test]
    fn spawning_a_missing_executable_is_reported_with_its_path() {
        let exe = Path::new(r"C:\orrery-does-not-exist\orrery.exe");
        let error = spawn_gui(exe).unwrap_err();
        assert!(format!("{error:#}").contains("orrery.exe"));
    }
}
