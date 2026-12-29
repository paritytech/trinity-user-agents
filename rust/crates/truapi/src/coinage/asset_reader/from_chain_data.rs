//! What the chain stores about a coin or an entry, as the ledger keeps it.

use super::ChainEntry;
use crate::{
	coinage::{
		ChainParams, Exponent,
		chain::{AliasState, ChainCoin},
		ledger::{CoinOnChain, CoinRead, EntryOnChain, EntryRead},
	},
	runtime::membership::MemberInclusion,
};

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

impl EntryRead {
	/// What `entry` is to the layer. Its ring expires one ring lifetime after it was
	/// closed.
	pub fn from_chain_data(entry: ChainEntry, params: &ChainParams) -> Self {
		let (page, position, ring) = match entry.inclusion {
			None => return Self::Absent,
			Some(MemberInclusion::Onboarding) => return Self::Onboarding,
			Some(MemberInclusion::Suspended) => return Self::Suspended,
			Some(MemberInclusion::Included { page, position, ring }) => (page, position, ring),
		};
		let lifetime = params.config().ring_lifetime.as_secs();
		let in_ring = EntryOnChain {
			ring: ring.ring_index,
			revision: ring.revision,
			page,
			position,
			members: ring.members,
			included: ring.included,
			closed: ring.immutable_since.is_some(),
			expires_at: ring.immutable_since.map(|since| since + lifetime),
			locked_until: lock_end(entry.alias),
			unloaded: entry.unloaded_in_ring,
		};
		match entry.alias {
			Some(AliasState::Unloaded) => Self::Unloaded(in_ring),
			Some(AliasState::Locked(_)) | None => Self::Included(in_ring),
		}
	}
}

/// When the lock of an alias ends, in Unix seconds.
fn lock_end(alias: Option<AliasState>) -> Option<u64> {
	match alias {
		Some(AliasState::Locked(until)) => Some(until),
		Some(AliasState::Unloaded) | None => None,
	}
}

#[cfg(test)]
mod tests;
