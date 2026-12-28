//! [`ClaimParams`]: what the ledger stores with each claim.

use parity_scale_codec::{Decode, Encode, Error as CodecError, Input};
use subxt::utils::AccountId32;

use crate::durable::PolicyParams;

/// What ends the tries of a claim.
///
/// It is stored as one `u64`, the deadline, and not as the encoding of the enum. Claims
/// that were stored when each one had a deadline still decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgasClaimRetryLimit {
	/// This unix time in seconds, or five attempts. The claim also ends when the person
	/// cannot claim at all today.
	Until(u64),
	/// Nothing but its success. It waits while the person is in no ring and while the day
	/// has no free slot.
	Indefinite,
}

/// The stored time that stands for [`PgasClaimRetryLimit::Indefinite`].
const NO_DEADLINE: u64 = u64::MAX;

impl From<u64> for PgasClaimRetryLimit {
	fn from(stored: u64) -> Self {
		if stored == NO_DEADLINE { Self::Indefinite } else { Self::Until(stored) }
	}
}

impl From<PgasClaimRetryLimit> for u64 {
	fn from(timeout: PgasClaimRetryLimit) -> Self {
		match timeout {
			PgasClaimRetryLimit::Until(deadline) => deadline,
			PgasClaimRetryLimit::Indefinite => NO_DEADLINE,
		}
	}
}

impl Encode for PgasClaimRetryLimit {
	fn using_encoded<Returned, Use: FnOnce(&[u8]) -> Returned>(
		&self,
		use_encoded: Use,
	) -> Returned {
		u64::from(*self).using_encoded(use_encoded)
	}
}

impl Decode for PgasClaimRetryLimit {
	fn decode<Source: Input>(input: &mut Source) -> Result<Self, CodecError> {
		u64::decode(input).map(Self::from)
	}
}

/// Everything a claim is built from, so building it reads no table.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ClaimParams {
	/// The account the claim mints into.
	pub target: AccountId32,
	/// What ends the tries of the claim, by the host's clock. Fixed at registration, so a
	/// restart never extends it.
	pub retry_limit: PgasClaimRetryLimit,
}

impl From<ClaimParams> for PolicyParams {
	fn from(params: ClaimParams) -> Self {
		PolicyParams(params.encode())
	}
}

impl TryFrom<&PolicyParams> for ClaimParams {
	type Error = parity_scale_codec::Error;

	fn try_from(params: &PolicyParams) -> Result<Self, Self::Error> {
		Self::decode(&mut &params.0[..])
	}
}

#[cfg(test)]
mod tests;
