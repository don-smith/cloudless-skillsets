#![forbid(unsafe_code)]

use std::process::ExitCode;

use cloudless_generated_package_backend::{backend, picker::HELPER_ARG, picker_helper};
use cloudless_package_sdk::Package;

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
        Ok(runtime) => match runtime.block_on(Package::from_backend(backend()).serve()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Package Backend stopped: {error}");
                ExitCode::FAILURE
            }
        },
        Err(_) => ExitCode::FAILURE,
    }
}
