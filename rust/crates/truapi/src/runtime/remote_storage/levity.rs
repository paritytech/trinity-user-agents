//! The Levity backend: a product's tree kept in Bulletin transactions, free,
//! for one retention period at a time.
//!
//! [`LevityBackend`] reads and writes the tree. [`LevityRecord`] is where this
//! device keeps the root, the blobs Bulletin holds and their expiry, and the
//! plan. [`FreeTerms`] checks a plan target against what Levity offers.

mod backend;
mod bulletin;
mod plan;
mod record;

pub use backend::LevityBackend;
pub use bulletin::Bulletin;
pub use plan::{FreeTerms, FreeTermsError};
pub use record::{LevityPlan, LevityRecord};

#[cfg(test)]
mod tests;
