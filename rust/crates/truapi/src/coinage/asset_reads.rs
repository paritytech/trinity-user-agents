//! What the People chain shows of a coin or an entry at one block, as B2 stores
//! it. F1 stores these values, and C2 judges by them whether a transaction can
//! be built.

use core::time::Duration;

use super::{
	ChainParams, Exponent,
	chain::{AliasState, ChainCoin},
	ledger::{CoinOnChain, CoinRead, EntryOnChain, EntryRead},
};
use crate::runtime::membership::{MemberInclusion, RingState};

impl CoinRead {
	/// What `found` at a coin's account is to the layer. A coin of the layer's
	/// instance at an exponent it does not use counts as another instance's coin,
	/// because the layer cannot use it either.
	pub fn from_chain_data(found: Option<ChainCoin>, params: &ChainParams) -> Self {
		let Some(coin) = found else { return Self::Absent };
		let exponent = Exponent::from_chain(coin.value, params);
		match exponent.filter(|_| coin.instance == params.config().instance) {
			Some(exponent) => Self::Present(CoinOnChain {
				exponent,
				age: u32::from(coin.age),
				locked_until: coin.locked_until,
			}),
			None => Self::OtherInstance,
		}
	}
}

/// What the chain shows of an entry in a ring besides its position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingReads {
	/// The state of the entry's alias; none for a free one.
	pub alias: Option<AliasState>,
	/// How many aliases of the ring are unloaded; none when that is unknown.
	pub unloaded: Option<u32>,
}

impl EntryRead {
	/// What `inclusion` of an entry's key is to the layer. `reads` are of the ring
	/// that the key is in.
	pub fn from_chain_data(
		inclusion: Option<MemberInclusion>,
		reads: RingReads,
		params: &ChainParams,
	) -> Self {
		match inclusion {
			None => Self::Absent,
			Some(MemberInclusion::Onboarding) => Self::Onboarding,
			Some(MemberInclusion::Suspended) => Self::Suspended,
			Some(MemberInclusion::Included { page, position, ring }) => {
				let lifetime = params.config().ring_lifetime;
				let entry = EntryOnChain::from_chain_data(page, position, ring, reads, lifetime);
				match reads.alias {
					Some(AliasState::Unloaded) => Self::Unloaded(entry),
					Some(AliasState::Locked(_)) | None => Self::Included(entry),
				}
			},
		}
	}
}

impl EntryOnChain {
	/// The entry at `position` of `page` in a ring that lives for `lifetime` once it
	/// is full.
	fn from_chain_data(
		page: u32,
		position: u32,
		ring: RingState,
		reads: RingReads,
		lifetime: Duration,
	) -> Self {
		Self {
			ring: ring.ring_index,
			revision: ring.revision,
			page,
			position,
			members: ring.members,
			included: ring.included,
			closed: ring.immutable_since.is_some(),
			expires_at: ring.immutable_since.map(|since| since + lifetime.as_secs()),
			locked_until: locked_until(reads.alias),
			unloaded: reads.unloaded,
		}
	}
}

/// When the lock of an alias ends, in Unix seconds.
fn locked_until(alias: Option<AliasState>) -> Option<u64> {
	match alias {
		Some(AliasState::Locked(until)) => Some(until),
		Some(AliasState::Unloaded) | None => None,
	}
}

#[cfg(test)]
mod tests;
