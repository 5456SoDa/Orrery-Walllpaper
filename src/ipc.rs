//! Inter-process control of a running instance over a named pipe, plus the
//! single-instance guard that keeps only one instance alive.

use std::io::{Read, Write};
use std::path::PathBuf;

use interprocess::local_socket::{GenericNamespaced, ListenerOptions, Stream, prelude::*};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The name the running instance serves on. On Windows `interprocess` turns
/// this into the named pipe `\\.\pipe\orrery-v1`.
pub const PIPE_NAME: &str = "orrery-v1";

/// Largest message accepted over the pipe, as a guard against a bad length
/// prefix causing a huge allocation.
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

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
    let name = pipe.to_ns_name::<GenericNamespaced>()?;
    let mut stream = Stream::connect(name)?;
    write_message(request, &mut stream)?;
    read_message(&mut stream)
}

/// Serve requests on the default pipe until a [`Request::Quit`] is answered.
pub fn serve(handler: impl Fn(Request) -> Response + Send + 'static) -> anyhow::Result<()> {
    serve_on(PIPE_NAME, handler)
}

/// Serve requests on `pipe` until a [`Request::Quit`] is answered.
///
/// Each connection carries exactly one request and gets one response. A
/// malformed or vanished client is skipped so it cannot take the server down.
pub fn serve_on(
    pipe: &str,
    handler: impl Fn(Request) -> Response + Send + 'static,
) -> anyhow::Result<()> {
    let name = pipe.to_ns_name::<GenericNamespaced>()?;
    let listener = ListenerOptions::new().name(name).create_sync()?;

    for connection in listener.incoming() {
        let mut connection = connection?;
        let Ok(request) = read_message::<Request>(&mut connection) else {
            continue;
        };
        let quitting = matches!(request, Request::Quit);
        let response = handler(request);
        if write_message(&response, &mut connection).is_err() {
            continue;
        }
        if quitting {
            break;
        }
    }
    Ok(())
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
    use super::*;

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
