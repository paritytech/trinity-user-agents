//! Honour votes and clears made with the personhood key: the subject a
//! product names, the People chain's `Honour` state, the point a vote or a
//! clear uses, and the ledger that follows each one to a final status.
//!
//! The account holder on the device with the key runs them; see
//! `WalletAccountHolder::submit_honour`. They need the durable engine, so a
//! wasm32 host has none of this.

mod chain;
mod ledger;
#[cfg(test)]
mod live;
mod plan;
mod subject;

pub use chain::{
	BestowCallArgs, ClearCallArgs, HonourAuthExtension, HonourChain, HonourRuntime, PointInfo,
	point_context, subject_context,
};
pub use ledger::{HonourLedger, HonourRecord, RegisterError, with_honour};
pub use plan::{ClearPlan, Reservation, UserPoints, VotePlan};
pub use subject::Subject;
