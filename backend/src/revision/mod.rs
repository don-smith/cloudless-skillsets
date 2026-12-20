//! Revisions: the record format (`codec`), what the opened records show (`projection`), and the
//! shape of each skill set's history (`graph`).

pub mod codec;
pub mod graph;
pub mod projection;

#[cfg(test)]
mod graph_tests;
#[cfg(test)]
mod projection_tests;
#[cfg(test)]
mod tests;

pub use codec::{CodecError, PURPOSE, Revision, RevisionFile};
pub use graph::{Branch, History};
pub use projection::{Opened, Projected, Projection};
