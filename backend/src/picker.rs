//! The native folder chooser (plan decision D1), following the External Gateway's approach.
//!
//! A Package UI has no Shell folder picker, and a modal dialog cannot run inside the Backend's
//! async runtime, so the Backend runs its own executable again with [`HELPER_ARG`]. That child
//! enters [`crate::picker_helper`] before any runtime starts, opens the native dialog (AppKit on
//! macOS, GTK3 on a Linux desktop build) and prints one JSON line. Its stdin stays open as a
//! lifeline: when the parent goes away, the child exits.
//!
//! `picker.choose` is a subscription, not a request, because a person may browse for longer
//! than any request deadline. It emits one event and then nothing. A build
//! without a chooser refuses at once with `skillsets.picker_unavailable`; the typed path still
//! works there.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cloudless_package_sdk::{BackendError, EventSubscription, event_channel};
use serde::Deserialize;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// The only argument that starts the helper instead of the Backend.
pub const HELPER_ARG: &str = "--skillsets-picker";
/// The one request line the helper accepts.
pub const REQUEST: &[u8] = b"{\"version\":1,\"operation\":\"choose-folder\"}\n";
/// The largest response line.
pub const FRAME_BYTES: usize = 8192;
/// The longest path a selection may have, in bytes.
pub const PATH_BYTES: usize = 4096;
/// How long the helper has to exit after its answer.
const STOP: Duration = Duration::from_secs(5);

/// This build has no native chooser. Not retryable.
pub const PICKER_UNAVAILABLE: &str = "skillsets.picker_unavailable";
/// Another chooser is open. Retryable.
pub const PICKER_BUSY: &str = "skillsets.picker_busy";
/// The chooser failed. Retryable.
pub const PICKER_FAILED: &str = "skillsets.picker_failed";

/// Whether this build can open a native chooser.
#[must_use]
pub const fn available() -> bool {
    cfg!(any(
        target_os = "macos",
        all(target_os = "linux", feature = "linux-desktop-picker")
    ))
}

/// Whether `path` may be a selection: absolute, bounded and free of control characters.
#[must_use]
pub fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= PATH_BYTES
        && path.starts_with('/')
        && !path.chars().any(char::is_control)
}

/// What the helper answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Selected(String),
    Cancelled,
    Failed,
}

#[derive(Deserialize)]
#[serde(tag = "outcome", rename_all = "lowercase", deny_unknown_fields)]
enum Response {
    Selected { version: u8, path: String },
    Cancelled { version: u8 },
    Error { version: u8, code: String },
}

/// Parses the helper's one response line, newline included.
///
/// # Errors
///
/// Returns `skillsets.picker_failed` for anything but one well-formed version-1 line.
pub fn parse_response(bytes: &[u8]) -> Result<Outcome, BackendError> {
    if bytes.len() > FRAME_BYTES
        || !bytes.ends_with(b"\n")
        || bytes[..bytes.len() - 1].contains(&b'\n')
    {
        return Err(failed());
    }
    match serde_json::from_slice(bytes).map_err(|_| failed())? {
        Response::Selected { version: 1, path } if valid_path(&path) => Ok(Outcome::Selected(path)),
        Response::Cancelled { version: 1 } => Ok(Outcome::Cancelled),
        Response::Error { version: 1, code } if !code.is_empty() && code.len() <= 64 => {
            Ok(Outcome::Failed)
        }
        _ => Err(failed()),
    }
}

fn failed() -> BackendError {
    BackendError::new(PICKER_FAILED, true, json!({}))
}

/// At most one open chooser per activation.
#[derive(Default)]
pub struct Picker {
    busy: Arc<AtomicBool>,
}

struct Release(Arc<AtomicBool>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Picker {
    /// Opens the chooser in a helper child of `executable` and returns the subscription its one
    /// event arrives on. Closing the subscription kills the child.
    ///
    /// # Errors
    ///
    /// Returns `skillsets.picker_unavailable` in a build without a chooser, and
    /// `skillsets.picker_busy` while another chooser is open.
    pub fn choose(&self, executable: PathBuf) -> Result<EventSubscription, BackendError> {
        if !available() {
            return Err(BackendError::new(PICKER_UNAVAILABLE, false, json!({})));
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(BackendError::new(PICKER_BUSY, true, json!({})));
        }
        let release = Release(self.busy.clone());
        let (sender, subscription) = event_channel(1);
        tokio::spawn(async move {
            let _release = release;
            let outcome = tokio::select! {
                biased;
                () = sender.closed() => return,
                outcome = run_helper(executable) => outcome,
            };
            let _ = match outcome {
                Ok(Outcome::Selected(path)) => {
                    sender
                        .send(json!({ "outcome": "selected", "path": path }))
                        .await
                }
                Ok(Outcome::Cancelled) => sender.send(json!({ "outcome": "cancelled" })).await,
                Ok(Outcome::Failed) => sender.fail(failed()).await,
                Err(error) => sender.fail(error).await,
            };
        });
        Ok(subscription)
    }
}

async fn run_helper(executable: PathBuf) -> Result<Outcome, BackendError> {
    let mut child = Command::new(executable)
        .arg(HELPER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| failed())?;
    let mut lifeline = child.stdin.take().ok_or_else(failed)?;
    let mut stdout = child.stdout.take().ok_or_else(failed)?;
    lifeline.write_all(REQUEST).await.map_err(|_| failed())?;
    let mut bytes = Vec::new();
    loop {
        let byte = stdout.read_u8().await.map_err(|_| failed())?;
        bytes.push(byte);
        if bytes.len() > FRAME_BYTES {
            return Err(failed());
        }
        if byte == b'\n' {
            break;
        }
    }
    let outcome = parse_response(&bytes)?;
    drop(lifeline);
    let status = tokio::time::timeout(STOP, child.wait())
        .await
        .map_err(|_| failed())?
        .map_err(|_| failed())?;
    if !status.success() {
        return Err(failed());
    }
    // The parent checks the selection again before it maps anything; this only refuses a path
    // that no longer resolves.
    if let Outcome::Selected(path) = &outcome {
        let path = path.clone();
        let canonical = tokio::task::spawn_blocking(move || PathBuf::from(path).canonicalize())
            .await
            .map_err(|_| failed())?
            .map_err(|_| failed())?;
        let text = canonical
            .to_str()
            .filter(|text| valid_path(text))
            .ok_or_else(failed)?;
        return Ok(Outcome::Selected(text.to_owned()));
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn responses_are_one_closed_version_1_line() {
        assert_eq!(
            parse_response(
                b"{\"version\":1,\"outcome\":\"selected\",\"path\":\"/home/someone/kit\"}\n"
            )
            .unwrap(),
            Outcome::Selected("/home/someone/kit".to_owned())
        );
        assert_eq!(
            parse_response(b"{\"version\":1,\"outcome\":\"cancelled\"}\n").unwrap(),
            Outcome::Cancelled
        );
        assert_eq!(
            parse_response(b"{\"version\":1,\"outcome\":\"error\",\"code\":\"picker_failed\"}\n")
                .unwrap(),
            Outcome::Failed
        );
        for bad in [
            &b"{\"version\":1,\"outcome\":\"cancelled\"}"[..],
            b"{\"version\":2,\"outcome\":\"cancelled\"}\n",
            b"{\"version\":1,\"outcome\":\"cancelled\",\"extra\":1}\n",
            b"{\"version\":1,\"outcome\":\"selected\",\"path\":\"relative\"}\n",
            b"{\"version\":1,\"outcome\":\"selected\",\"path\":\"/a\\nb\"}\n",
            b"{\"version\":1,\"outcome\":\"cancelled\"}\n\n",
            b"not json\n",
        ] {
            assert_eq!(
                parse_response(bad).unwrap_err().code(),
                PICKER_FAILED,
                "{bad:?}"
            );
        }
    }

    #[test]
    fn paths_are_absolute_bounded_and_control_free() {
        assert!(valid_path("/a"));
        assert!(!valid_path(""));
        assert!(!valid_path("a/b"));
        assert!(!valid_path("/a\tb"));
        assert!(!valid_path(&format!("/{}", "a".repeat(PATH_BYTES))));
    }

    #[cfg(not(any(
        target_os = "macos",
        all(target_os = "linux", feature = "linux-desktop-picker")
    )))]
    #[tokio::test]
    async fn a_build_without_a_chooser_refuses_at_once() {
        let Err(refused) = Picker::default().choose(PathBuf::from("/nonexistent")) else {
            panic!("a build without a chooser must refuse");
        };
        assert_eq!(refused.code(), PICKER_UNAVAILABLE);
        assert!(!refused.retryable());
    }
}
