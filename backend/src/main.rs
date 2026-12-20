#![forbid(unsafe_code)]

use std::process::ExitCode;

use cloudless_generated_package_backend::{picker::HELPER_ARG, picker_helper, router};

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // The folder chooser helper runs before any async runtime, on the main thread (AppKit needs
    // it there). Any other argument list starts the Backend.
    if arguments.len() == 1 && arguments[0] == HELPER_ARG {
        return ExitCode::from(picker_helper::entry());
    }
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(router().run()),
        Err(_) => ExitCode::FAILURE,
    }
}
