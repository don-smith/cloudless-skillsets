//! Revisions: the record format (`codec`) and what the opened records show (`projection`).

pub mod codec;
pub mod projection;

#[cfg(test)]
mod projection_tests;
#[cfg(test)]
mod tests;

pub use codec::{CodecError, PURPOSE, Revision, RevisionFile};
pub use projection::{Opened, Projected, Projection};
