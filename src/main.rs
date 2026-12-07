use anyhow::Context;

use orrery::cli::Cli;
use orrery::ipc::{self, Request, Response};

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

    match ipc::send_request(&request).context("talking to the running Orrery instance")? {
        Response::Ok => Ok(()),
        Response::Data(data) => {
            println!("{data}");
            Ok(())
        }
        Response::Error(error) => anyhow::bail!(error),
    }
}
