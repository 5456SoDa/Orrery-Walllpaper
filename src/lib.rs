pub mod cli;
pub mod config;
pub mod engines;
pub mod ipc;
pub mod library;
pub mod rules;
#[cfg(windows)]
pub mod ui;
#[cfg(windows)]
pub mod win;

pub fn run() -> anyhow::Result<()> {
    Ok(())
}
