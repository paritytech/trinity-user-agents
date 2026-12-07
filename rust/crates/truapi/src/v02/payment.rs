//! Payment messages v0.2 redefines: a top-up is started under a caller-chosen
//! id, returns once the host has accepted it, and is followed with
//! `top_up_status_subscribe`. Its errors gain `SourceBusy`, `InvalidAmount`,
//! `AlreadyExists` and `FundingNotServed`, and lose the outcomes that are now
//! statuses (`InsufficientFunds`, `PartialPayment`).

use alloc::string::String;
use parity_scale_codec::{Decode, Encode};

use crate::v01::PaymentTopUpSource;

/// Request to top up the product payment balance.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostPaymentTopUpRequest {
	/// Optional purse selector. `None` means MAIN_PURSE.
	pub into: Option<u32>,
	/// Amount to top up.
	pub amount: u128,
	/// Funding source for the top-up.
	pub source: PaymentTopUpSource,
	/// Caller-chosen id the top-up's status is followed by. Reusing one is
	/// refused with `AlreadyExists`, which makes a retried call safe.
	pub id: [u8; 32],
	/// The funding session this top-up credits, when a funding provider's
	/// worker starts it for one it serves.
	pub funding: Option<String>,
}

/// Error from [`crate::api::Payment::top_up`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode, derive_more::Display)]
pub enum HostPaymentTopUpError {
	/// The source key is malformed, or the source was not found.
	#[display("invalid top-up source")]
	InvalidSource,
	/// Another top-up from the same source is still running.
	#[display("another top-up from this source is running")]
	SourceBusy,
	/// The amount is zero.
	#[display("the top-up amount is zero")]
	InvalidAmount,
	/// Catch-all.
	#[display("{reason}")]
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
	/// A top-up with this id already exists.
	#[display("a top-up with this id already exists")]
	AlreadyExists,
	/// The funding session named is not open and served by this worker for
	/// inbound funds.
	#[display("the funding session does not take this top-up")]
	FundingNotServed,
}
