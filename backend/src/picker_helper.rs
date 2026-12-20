//! The folder chooser helper, entered with [`crate::picker::HELPER_ARG`] before any async
//! runtime starts. On macOS, AppKit and synchronous RFD run on the main thread. Linux desktop
//! builds use RFD's GTK3 folder dialog, like the Cloudless Shell. A build without a chooser
//! validates the request and answers with an error.
//!
//! The helper reads one fixed request line, keeps stdin open as a lifeline (end of input or any
//! extra byte ends the process), opens the dialog, and prints one JSON line.

use std::io::{Read, Write};

use serde_json::json;

use crate::picker::{FRAME_BYTES, REQUEST};

fn emit(value: &serde_json::Value) -> u8 {
    let Ok(mut bytes) = serde_json::to_vec(value) else {
        return 2;
    };
    bytes.push(b'\n');
    if bytes.len() > FRAME_BYTES || std::io::stdout().lock().write_all(&bytes).is_err() {
        return 2;
    }
    0
}

fn fail(code: &str) -> u8 {
    let _ = emit(&json!({ "version": 1, "outcome": "error", "code": code }));
    2
}

fn establish_lifeline() -> std::io::Result<()> {
    let mut request = vec![0; REQUEST.len()];
    std::io::stdin().read_exact(&mut request)?;
    if request != REQUEST {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    std::thread::Builder::new()
        .name("picker-lifeline".into())
        .spawn(|| {
            let mut byte = [0];
            let _ = std::io::stdin().read(&mut byte);
            std::process::exit(73);
        })?;
    Ok(())
}

/// Runs the helper and returns its exit code.
#[must_use]
pub fn entry() -> u8 {
    if establish_lifeline().is_err() {
        return fail("picker_request_invalid");
    }
    choose()
}

#[cfg(not(any(
    target_os = "macos",
    all(target_os = "linux", feature = "linux-desktop-picker")
)))]
fn choose() -> u8 {
    fail("picker_unavailable")
}

#[cfg(any(
    target_os = "macos",
    all(target_os = "linux", feature = "linux-desktop-picker")
))]
fn choose() -> u8 {
    #[cfg(target_os = "macos")]
    {
        let Some(main) = objc2::MainThreadMarker::new() else {
            return fail("picker_failed");
        };
        objc2_app_kit::NSApplication::sharedApplication(main).finishLaunching();
    }
    let selected = rfd::FileDialog::new()
        .set_title("Choose a skill set folder")
        .pick_folder();
    match selected {
        None => emit(&json!({ "version": 1, "outcome": "cancelled" })),
        Some(path) => match path.canonicalize().ok().and_then(|path| {
            path.to_str()
                .filter(|text| crate::picker::valid_path(text))
                .map(str::to_owned)
        }) {
            Some(path) => emit(&json!({ "version": 1, "outcome": "selected", "path": path })),
            None => fail("picker_path_invalid"),
        },
    }
}
