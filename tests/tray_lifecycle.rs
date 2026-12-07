//! Integration test for the tray icon thread lifecycle.
//!
//! Needs an interactive desktop session, so it is ignored by default:
//! `cargo test --test tray_lifecycle -- --ignored`

use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use orrery::win::tray::spawn_tray;

/// How long dropping the tray handle may take before it counts as a hang.
const DROP_TIMEOUT: Duration = Duration::from_secs(5);

#[test]
#[ignore = "requires an interactive desktop session"]
fn tray_starts_and_stops_cleanly() {
    let (sender, receiver) = channel();
    let handle = spawn_tray(sender).expect("starting the tray icon");
    assert!(
        receiver.try_recv().is_err(),
        "no action may be sent before the user picks one"
    );

    // Drop on another thread so a hung shutdown fails the test after a
    // bounded time instead of hanging the test binary.
    let (dropped_sender, dropped_receiver) = channel();
    let dropper = thread::spawn(move || {
        drop(handle);
        let _ = dropped_sender.send(());
    });
    dropped_receiver
        .recv_timeout(DROP_TIMEOUT)
        .expect("dropping the tray handle must not hang");
    dropper.join().expect("the dropping thread must not panic");
}
