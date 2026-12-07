//! Integration test for the tray icon thread lifecycle.
//!
//! Needs an interactive desktop session, so it is ignored by default:
//! `cargo test --test tray_lifecycle -- --ignored`

use std::sync::mpsc::channel;

use orrery::win::tray::spawn_tray;

#[test]
#[ignore = "requires an interactive desktop session"]
fn tray_starts_and_stops_cleanly() {
    let (sender, receiver) = channel();
    let handle = spawn_tray(sender).expect("starting the tray icon");
    assert!(
        receiver.try_recv().is_err(),
        "no action may be sent before the user picks one"
    );
    // Dropping posts WM_QUIT to the tray thread and joins it, so this must
    // return instead of hanging.
    drop(handle);
}
