#[cfg(windows)]
pub mod app;
pub mod cli;
pub mod config;
pub mod engines;
pub mod ipc;
pub mod library;
pub mod lively_info;
pub mod logging;
pub mod rules;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod win;

/// Open the GUI. `minimized` starts it hidden in the tray, which is what
/// autostart asks for with its `--minimized` flag.
#[cfg(windows)]
pub fn run(minimized: bool) -> anyhow::Result<()> {
    app::run_app_with(app::LaunchOptions { minimized })
}

/// Open the GUI. Nothing opens yet on platforms without a desktop host.
#[cfg(not(windows))]
pub fn run(_minimized: bool) -> anyhow::Result<()> {
    Ok(())
}
