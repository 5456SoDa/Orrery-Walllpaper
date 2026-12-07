//! Integration test for the named-pipe IPC: a server thread answers requests
//! sent by the client half of the same process.

use std::thread;
use std::time::{Duration, Instant};

use orrery::ipc::{Request, Response, send_request_to, serve_on};

/// How long the server may take to bind its pipe before the test gives up.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

#[test]
fn pause_roundtrips_over_a_named_pipe() {
    // A per-test pipe name so parallel test binaries never collide.
    let pipe = format!("orrery-v1-test-{}", std::process::id());
    let server_pipe = pipe.clone();

    let server = thread::spawn(move || {
        serve_on(&server_pipe, |request| match request {
            Request::Pause => Response::Ok,
            Request::Quit => Response::Ok,
            other => Response::Error(format!("unexpected request: {other:?}")),
        })
    });

    // The server binds asynchronously, so retry until it answers or time runs out.
    let deadline = Instant::now() + READY_TIMEOUT;
    let response = loop {
        match send_request_to(&pipe, &Request::Pause) {
            Ok(response) => break response,
            Err(error) => {
                assert!(
                    Instant::now() < deadline,
                    "IPC server did not answer within {READY_TIMEOUT:?}: {error:#}"
                );
                thread::sleep(Duration::from_millis(10));
            }
        }
    };
    assert_eq!(response, Response::Ok);

    assert_eq!(
        send_request_to(&pipe, &Request::Quit).expect("sending quit"),
        Response::Ok
    );
    server
        .join()
        .expect("server thread panicked")
        .expect("server failed");
}
