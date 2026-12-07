//! Integration test for the Run-key registry helpers.
//!
//! Everything is written under `HKCU\Software\OrreryTest\Run`, never the real
//! Run key, and the test key is removed afterwards.

use orrery::win::autostart::{delete_run_command, read_run_command, write_run_command};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW};
use windows::core::w;

const TEST_KEY: &str = r"Software\OrreryTest\Run";
const TEST_VALUE: &str = "OrreryTest";
const COMMAND: &str = r#""C:\Program Files\Orrery\orrery.exe" --minimized"#;

/// Removes the test value and key on drop, even when the test panics.
struct TestKeyGuard;

impl TestKeyGuard {
    fn new() -> Self {
        let guard = Self;
        guard
            .remove()
            .expect("cleaning the test key before the test");
        guard
    }

    fn remove(&self) -> anyhow::Result<()> {
        delete_run_command(TEST_KEY, TEST_VALUE)?;
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, w!(r"Software\OrreryTest\Run"));
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, w!(r"Software\OrreryTest"));
        }
        Ok(())
    }
}

impl Drop for TestKeyGuard {
    fn drop(&mut self) {
        if let Err(error) = self.remove() {
            eprintln!("cleaning up the autostart test key failed: {error:#}");
        }
    }
}

#[test]
fn run_value_round_trips_under_the_test_key() {
    let _guard = TestKeyGuard::new();

    assert_eq!(
        read_run_command(TEST_KEY, TEST_VALUE).unwrap(),
        None,
        "the test value must not exist before the test"
    );

    write_run_command(TEST_KEY, TEST_VALUE, COMMAND).unwrap();
    assert_eq!(
        read_run_command(TEST_KEY, TEST_VALUE).unwrap().as_deref(),
        Some(COMMAND)
    );

    write_run_command(TEST_KEY, TEST_VALUE, "second command").unwrap();
    assert_eq!(
        read_run_command(TEST_KEY, TEST_VALUE).unwrap().as_deref(),
        Some("second command"),
        "writing an existing value must overwrite it"
    );

    delete_run_command(TEST_KEY, TEST_VALUE).unwrap();
    assert_eq!(read_run_command(TEST_KEY, TEST_VALUE).unwrap(), None);

    delete_run_command(TEST_KEY, TEST_VALUE).expect("deleting a missing value must not fail");
}
