//! Honour votes and clears made with the personhood key: the subject of a
//! vote, the People chain's `Honour` state, the point a vote or a clear
//! uses, and the ledger that follows each one to a final status.
//!
//! The account holder on the device with the key runs them; see
//! `WalletAccountHolder::submit_honour`. They need the durable engine, so a
//! wasm32 host has none of this.

mod chain;
mod ledger;
mod plan;
mod subject;

pub use chain::{
	BESTOW_CALL, BestowCallArgs, CLEAR_CALL, ClearCallArgs, HONOUR_PALLET, HonourAuthExtension,
	HonourChain, HonourRuntime, PointInfo, point_context, subject_context,
};
pub use ledger::{HonourLedger, HonourRecord, RegisterError, with_honour};
pub use plan::{Reservation, UserPoints};
pub use subject::subject_id;

#[cfg(test)]
mod tests;
