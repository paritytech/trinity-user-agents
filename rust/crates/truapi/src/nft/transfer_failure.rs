//! [`TransferFailure`]: why an NFT transfer failed, as the NFT policy gives
//! it up and as the operation status reports it.

use parity_scale_codec::{Decode, DecodeAll, Encode};

use crate::durable::GiveUpReason;

/// Why an NFT transfer can no longer land.
///
/// Its SCALE encoding is stored as the transfer's give-up reason, so a variant
/// keeps its position once released, and a new one goes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum TransferFailure {
	/// Someone else moved the NFT out of the source key, such as the other
	/// side of a cheque.
	MovedByOtherParty,
	/// The wait limit passed while the source key did not hold the NFT, the
	/// source was locked, or the transfer could not be signed.
	TimedOut,
	/// The transfer is paid, and the PGAS claim that pays for it failed.
	Unfunded,
	/// The transfer is fee-less, and the NFT has no fee-less move left.
	MovesExhausted,
	/// Any other cause.
	Other,
}

impl From<TransferFailure> for GiveUpReason {
	fn from(failure: TransferFailure) -> Self {
		Self(failure.encode())
	}
}

/// The cause the NFT policy gave a transfer up with. A transfer that failed
/// some other way has an empty reason, which reads as
/// [`TransferFailure::Other`].
impl From<&GiveUpReason> for TransferFailure {
	fn from(reason: &GiveUpReason) -> Self {
		let decoded = Self::decode_all(&mut reason.0.as_slice());
		decoded.unwrap_or(Self::Other)
	}
}

#[cfg(test)]
mod tests;
