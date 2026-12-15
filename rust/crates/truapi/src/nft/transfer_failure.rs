//! [`TransferFailure`]: why an NFT transfer failed, as the NFT policy gives
//! it up and as the operation status reports it.

use parity_scale_codec::{Decode, DecodeAll, Encode};

use crate::durable::{DurableTxFailureKind, DurableTxStatus, GiveUpReason};

/// Why an NFT transfer can no longer land.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum TransferFailure {
	/// Someone else moved the NFT out of the source key, such as the other
	/// side of a cheque.
	MovedByOtherParty,
	/// The source key did not hold the NFT, or the transfer could not be
	/// signed, before its wait limit.
	TimedOut,
	/// The transfer is paid, and the PGAS claim that pays for it failed.
	Unfunded,
	/// The transfer is fee-less, and the NFT has no fee-less move left.
	MovesExhausted,
	/// Any other cause.
	Other,
}

impl TransferFailure {
	/// Why a transfer that failed with `status` failed: the reason its policy
	/// gave it up with, or [`Self::Other`] for a failure it did not give.
	pub fn of_failed_transfer(status: DurableTxStatus, reason: Option<&GiveUpReason>) -> Self {
		let given = reason.filter(|_| status == DurableTxStatus::Failure(DurableTxFailureKind::Abandoned));
		given.and_then(|reason| Self::decode_all(&mut reason.0.as_slice()).ok()).unwrap_or(Self::Other)
	}
}

impl From<TransferFailure> for GiveUpReason {
	fn from(failure: TransferFailure) -> Self {
		Self(failure.encode())
	}
}

#[cfg(test)]
mod tests;
