#![cfg(windows)]

//! Integration smoke test of `orrery diagnose`: it must print the environment
//! report and exit successfully, with or without `mpv-2.dll` on the machine.

use std::process::Command;

#[test]
fn diagnose_prints_the_environment_and_exits_zero() {
    let output = Command::new(env!("CARGO_BIN_EXE_orrery"))
        .arg("diagnose")
        .output()
        .expect("running orrery diagnose");

    assert!(output.status.success(), "diagnose failed: {output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for field in [
        "os:",
        "arch:",
        "monitors:",
        "workerw:",
        "mpv dll:",
        "webview2:",
        "config:",
        "power:",
        "remote desktop:",
        "fullscreen:",
        "foreground:",
    ] {
        assert!(stdout.contains(field), "missing {field:?} in:\n{stdout}");
    }
}
