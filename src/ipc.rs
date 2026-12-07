//! Inter-process control of a running instance over a named pipe, plus the
//! single-instance guard that keeps only one instance alive.

use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::local_socket::{
    GenericNamespaced, ListenerNonblockingMode, ListenerOptions, Stream, prelude::*,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The name the running instance serves on. On Windows `interprocess` turns
/// this into the named pipe `\\.\pipe\orrery-v1`.
pub const PIPE_NAME: &str = "orrery-v1";

/// Largest message accepted over the pipe, as a guard against a bad length
/// prefix causing a huge allocation.
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Delay between connection attempts while waiting for a server.
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_millis(50);

/// How often the server checks for shutdown while no client connects.
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// A command from the CLI (or, later, the tray or UI) to the running instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// Pause playback on every monitor.
    Pause,
    /// Resume playback.
    Resume,
    /// Switch to the next wallpaper in the library.
    Next,
    /// Set the wallpaper, optionally on one monitor only.
    Set {
        path: PathBuf,
        monitor: Option<String>,
    },
    /// List the wallpapers in the library.
    List,
    /// Print diagnostic information.
    Diagnose,
    /// Quit the running instance.
    Quit,
}

/// The running instance's answer to a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    /// The request succeeded and produced no output.
    Ok,
    /// The request succeeded with textual output.
    Data(String),
    /// The request failed.
    Error(String),
}

/// Send a request to the running instance on the default pipe.
pub fn send_request(request: &Request) -> anyhow::Result<Response> {
    send_request_to(PIPE_NAME, request)
}

/// Send a request to a server listening on `pipe`.
pub fn send_request_to(pipe: &str, request: &Request) -> anyhow::Result<Response> {
    let mut stream = connect(pipe)?;
    exchange(&mut stream, request)
}

/// Send `request` once a server on `pipe` accepts connections, retrying for up
/// to `timeout`. Unlike retrying the whole exchange, this sends the request at
/// most once, so a `next` cannot skip two wallpapers.
pub fn send_request_when_serving(
    pipe: &str,
    request: &Request,
    timeout: Duration,
) -> anyhow::Result<Response> {
    let deadline = Instant::now() + timeout;
    let mut stream = loop {
        match connect(pipe) {
            Ok(stream) => break stream,
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(error.context(format!(
                        "no server on {pipe} accepted a connection within {timeout:?}"
                    )));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                thread::sleep(CONNECT_RETRY_INTERVAL.min(remaining));
            }
        }
    };
    exchange(&mut stream, request)
}

/// Serve requests on the default pipe until a [`Request::Quit`] is answered.
pub fn serve(handler: impl Fn(Request) -> Response + Send + 'static) -> anyhow::Result<()> {
    serve_on(PIPE_NAME, handler)
}

/// Serve requests on `pipe` until a [`Request::Quit`] is answered.
///
/// Each connection is handled on its own thread, so a client that connects and
/// never writes cannot block the server or later clients. A malformed or
/// vanished client is simply dropped.
pub fn serve_on(
    pipe: &str,
    handler: impl Fn(Request) -> Response + Send + 'static,
) -> anyhow::Result<()> {
    let name = pipe.to_ns_name::<GenericNamespaced>()?;
    // Nonblocking accept lets the loop notice a `Quit` handled by a worker.
    let listener = ListenerOptions::new()
        .name(name)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()?;
    let handler = Arc::new(Mutex::new(handler));
    let quitting = Arc::new(AtomicBool::new(false));

    loop {
        if quitting.load(Ordering::Acquire) {
            break;
        }
        match listener.accept() {
            Ok(connection) => {
                let handler = Arc::clone(&handler);
                let quitting = Arc::clone(&quitting);
                thread::spawn(move || handle_connection(connection, &handler, &quitting));
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(SHUTDOWN_POLL_INTERVAL);
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Answer one request on `connection`, marking `quitting` after a `Quit` has
/// been answered.
fn handle_connection(
    mut connection: Stream,
    handler: &Mutex<impl Fn(Request) -> Response>,
    quitting: &AtomicBool,
) {
    let Ok(request) = read_message::<Request>(&mut connection) else {
        return;
    };
    let quit = matches!(request, Request::Quit);
    let response = {
        let handler = handler
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (*handler)(request)
    };
    if write_message(&response, &mut connection).is_ok() && quit {
        quitting.store(true, Ordering::Release);
    }
}

/// Connect to a server listening on `pipe`.
fn connect(pipe: &str) -> anyhow::Result<Stream> {
    let name = pipe.to_ns_name::<GenericNamespaced>()?;
    Ok(Stream::connect(name)?)
}

/// Send one request and read its response on an established connection.
fn exchange(stream: &mut Stream, request: &Request) -> anyhow::Result<Response> {
    write_message(request, stream)?;
    read_message(stream)
}

/// Write one length-prefixed JSON message.
fn write_message(message: &impl Serialize, stream: &mut impl Write) -> anyhow::Result<()> {
    let payload = serde_json::to_vec(message)?;
    let length = u32::try_from(payload.len())?;
    stream.write_all(&length.to_le_bytes())?;
    stream.write_all(&payload)?;
    stream.flush()?;
    Ok(())
}

/// Read one length-prefixed JSON message.
fn read_message<T: DeserializeOwned>(stream: &mut impl Read) -> anyhow::Result<T> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    anyhow::ensure!(
        length <= MAX_MESSAGE_BYTES,
        "IPC message of {length} bytes exceeds the {MAX_MESSAGE_BYTES} byte limit"
    );
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

#[cfg(windows)]
mod single_instance {
    use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::PCWSTR;

    /// Named mutex held by a running instance. `Local\` scopes it to the
    /// current user session.
    const INSTANCE_MUTEX: &str = "Local\\OrreryInstance";

    /// Keeps the single-instance mutex alive; dropping it lets another
    /// instance start.
    pub struct SingleInstanceGuard(HANDLE);

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// Take the single-instance mutex, or `None` when another instance holds it.
    pub fn acquire_single_instance() -> anyhow::Result<Option<SingleInstanceGuard>> {
        acquire_named(INSTANCE_MUTEX)
    }

    /// [`acquire_single_instance`] for an arbitrary mutex name, so tests can
    /// avoid colliding with a real running instance.
    pub(super) fn acquire_named(name: &str) -> anyhow::Result<Option<SingleInstanceGuard>> {
        let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }?;
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let _ = unsafe { CloseHandle(handle) };
            Ok(None)
        } else {
            Ok(Some(SingleInstanceGuard(handle)))
        }
    }
}

#[cfg(not(windows))]
mod single_instance {
    /// Placeholder on platforms without the Win32 mutex: single-instance
    /// protection is Windows-only, so this guard does nothing.
    pub struct SingleInstanceGuard;

    pub fn acquire_single_instance() -> anyhow::Result<Option<SingleInstanceGuard>> {
        Ok(Some(SingleInstanceGuard))
    }
}

pub use single_instance::{SingleInstanceGuard, acquire_single_instance};

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// Echo every request, so tests only have to care about the transport.
    fn echo(request: Request) -> Response {
        match request {
            Request::Quit => Response::Ok,
            other => Response::Data(format!("{other:?}")),
        }
    }

    #[test]
    fn request_and_response_survive_a_json_roundtrip() {
        let request = Request::Set {
            path: PathBuf::from(r"C:\a b\video.mp4"),
            monitor: Some(r"\\.\DISPLAY2".to_owned()),
        };
        let encoded = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&encoded).unwrap(), request);

        for response in [
            Response::Ok,
            Response::Data("2 wallpapers".to_owned()),
            Response::Error("mpv-2.dll not found".to_owned()),
        ] {
            let encoded = serde_json::to_string(&response).unwrap();
            assert_eq!(
                serde_json::from_str::<Response>(&encoded).unwrap(),
                response
            );
        }
    }

    #[test]
    fn send_when_serving_waits_for_a_late_server() {
        let pipe = format!("orrery-v1-late-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            serve_on(&server_pipe, echo)
        });

        let response = send_request_when_serving(&pipe, &Request::Pause, Duration::from_secs(2))
            .expect("the late server should be reached");
        assert_eq!(response, Response::Data("Pause".to_owned()));

        assert_eq!(
            send_request_to(&pipe, &Request::Quit).unwrap(),
            Response::Ok
        );
        server.join().expect("server thread panicked").unwrap();
    }

    #[test]
    fn send_when_serving_gives_up_after_the_timeout() {
        let pipe = format!("orrery-v1-absent-{}", std::process::id());
        let timeout = Duration::from_millis(50);
        let started = Instant::now();

        let result = send_request_when_serving(&pipe, &Request::Pause, timeout);

        assert!(result.is_err());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "must give up near the timeout, took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn a_stalled_client_does_not_block_later_requests() {
        let pipe = format!("orrery-v1-stalled-{}", std::process::id());
        let server_pipe = pipe.clone();
        let server = thread::spawn(move || serve_on(&server_pipe, echo));

        // Connect like a client that will never send anything, retrying until
        // the server has bound its pipe, and then hold the connection open.
        let deadline = Instant::now() + Duration::from_secs(2);
        let stalled = loop {
            match connect(&pipe) {
                Ok(stream) => break stream,
                Err(error) => {
                    assert!(Instant::now() < deadline, "server did not start: {error:#}");
                    thread::sleep(Duration::from_millis(10));
                }
            }
        };

        // A real request must still be answered while the stalled client is open.
        let (sender, receiver) = mpsc::channel();
        let request_pipe = pipe.clone();
        thread::spawn(move || {
            let _ = sender.send(send_request_to(&request_pipe, &Request::Pause));
        });
        let response = receiver
            .recv_timeout(Duration::from_secs(2))
            .expect("a stalled client must not block later requests");
        assert_eq!(response.unwrap(), Response::Data("Pause".to_owned()));

        // Shut the server down, then release the stalled connection.
        assert_eq!(
            send_request_to(&pipe, &Request::Quit).unwrap(),
            Response::Ok
        );
        drop(stalled);
        server.join().expect("server thread panicked").unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn single_instance_guard_is_exclusive() {
        let name = format!("Local\\OrreryInstance-test-{}", std::process::id());

        let first = single_instance::acquire_named(&name)
            .expect("acquiring the first guard")
            .expect("the first acquire must succeed");
        assert!(
            single_instance::acquire_named(&name)
                .expect("acquiring a second guard")
                .is_none(),
            "a second acquire must see the first instance"
        );
        drop(first);
        assert!(
            single_instance::acquire_named(&name)
                .expect("reacquiring after drop")
                .is_some(),
            "acquiring after the guard is dropped must succeed"
        );
    }
}
