//! File logging: daily-rotated logs under `%APPDATA%\Orrery\logs`.

use std::path::PathBuf;

use anyhow::Context;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::LevelFilter;

/// Log level used for the file log.
const LEVEL: LevelFilter = LevelFilter::INFO;

/// Directory of the log files: `%APPDATA%\Orrery\logs`.
pub fn log_dir() -> PathBuf {
    let appdata =
        std::env::var_os("APPDATA").unwrap_or_else(|| std::env::temp_dir().into_os_string());
    PathBuf::from(appdata).join("Orrery").join("logs")
}

/// Start logging to a daily-rotated file named `orrery.<date>.log`.
///
/// The returned guard must stay alive for as long as log lines should be
/// written: dropping it flushes the background writer.
pub fn init() -> anyhow::Result<WorkerGuard> {
    let dir = log_dir();
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("creating the log directory {}", dir.display()))?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("orrery")
        .filename_suffix("log")
        .build(&dir)
        .context("opening the Orrery log file")?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    // A subscriber may already be installed (for example by a test harness);
    // keeping the existing one is fine.
    let _ = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(LEVEL)
        .try_init();
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn log_dir_is_orrery_logs_under_appdata() {
        assert!(log_dir().ends_with(Path::new("Orrery").join("logs")));
    }
}
