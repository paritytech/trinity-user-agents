//! [`ClaimParams`]: what the ledger stores with each claim.

use parity_scale_codec::{Decode, Encode, Error as CodecError, Input};
use subxt::utils::AccountId32;

use crate::durable::PolicyParams;

/// How long a claim is tried before it is given up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgasClaimRetryTimeout {
	/// Until this unix time in seconds, and in at most five attempts. The claim
	/// also ends when the person cannot claim at all today.
	Until(u64),
	/// Until the claim succeeds. It waits while the person is in no ring and
	/// while the day has no free slot.
	Indefinite,
}

/// The stored time that stands for [`PgasClaimRetryTimeout::Indefinite`].
const NO_DEADLINE: u64 = u64::MAX;

impl From<u64> for PgasClaimRetryTimeout {
	fn from(stored: u64) -> Self {
		if stored == NO_DEADLINE { Self::Indefinite } else { Self::Until(stored) }
	}
}

impl From<PgasClaimRetryTimeout> for u64 {
	fn from(timeout: PgasClaimRetryTimeout) -> Self {
		match timeout {
			PgasClaimRetryTimeout::Until(deadline) => deadline,
			PgasClaimRetryTimeout::Indefinite => NO_DEADLINE,
		}
	}
}

impl Encode for PgasClaimRetryTimeout {
	fn using_encoded<Returned, Use: FnOnce(&[u8]) -> Returned>(
		&self,
		use_encoded: Use,
	) -> Returned {
		u64::from(*self).using_encoded(use_encoded)
	}
}

impl Decode for PgasClaimRetryTimeout {
	fn decode<Source: Input>(input: &mut Source) -> Result<Self, CodecError> {
		u64::decode(input).map(Self::from)
	}
}

/// Everything a claim is built from, so building it reads no table.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ClaimParams {
	/// The account the claim mints into.
	pub target: AccountId32,
	/// How long attempts of the claim are built, by the host's clock. Fixed at
	/// registration, so a restart never extends it.
	pub retry_timeout: PgasClaimRetryTimeout,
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
