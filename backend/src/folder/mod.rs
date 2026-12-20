//! A skill set's folder: scanning, ignore rules, atomic writes, mapping checks and watching.
//!
//! The approach follows Documents folder sync (hash-based scan, atomic write, refusing to
//! overwrite a file that changed since it was read), with its own code (ADR 0059).

pub mod codec;
pub mod ignore;
pub mod mapping;
pub mod scan;
#[cfg(test)]
mod tests;
pub mod watch;

pub use codec::{FileHash, Mode, WriteRefused, sha256, write_atomic};
pub use ignore::{DEFAULT_IGNORES, Ignore};
pub use mapping::Refusal;
pub use scan::{Scan, ScannedFile, scan};
