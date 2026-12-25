//! What the pallets store, decoded into the layer's types. A stored value that
//! lacks a field, or holds something else in it, fails the read.

use subxt::ext::{scale_decode::DecodeAsType, scale_value::Value};

use super::{AliasState, ChainCoin};

/// A coin as `Coinage.CoinsByOwner` stores it, without its lock.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredCoin {
	instance_id: u32,
	value: i8,
	age: u16,
}

impl ChainCoin {
	/// The coin that `Coinage.CoinsByOwner` and `Coinage.LockedCoins` store for one
	/// owner.
	pub fn from_chain_data(coin: StoredCoin, lock: Option<StoredLock>) -> Self {
		let StoredCoin { instance_id, value, age } = coin;
		Self { instance: instance_id, value, age, locked_until: lock.map(|lock| lock.until) }
	}
}

/// A lock after a failed dispatch, on a coin or on an alias.
#[derive(Debug, DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredLock {
	/// When it ends, in Unix seconds.
	until: u64,
}

/// An alias's state as `Coinage.RecyclerAliasStates` stores it.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub enum StoredAliasState {
	/// Locked by a failed dispatch.
	Locked(StoredLock),
	/// Consumed by a successful unload.
	Unloaded,
}

impl From<StoredAliasState> for AliasState {
	fn from(stored: StoredAliasState) -> Self {
		match stored {
			StoredAliasState::Locked(lock) => Self::Locked(lock.until),
			StoredAliasState::Unloaded => Self::Unloaded,
		}
	}
}

/// The part of a coinage instance's record that names its external asset.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredInstance {
	/// The asset's identifier, as the chain gives it.
	pub asset_id: Value,
}

/// The part of `System.Account` that the layer reads.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredAccount {
	/// The account's next nonce.
	pub nonce: u32,
}

/// The part of `Assets.Account` that the layer reads.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredAssetAccount {
	/// What the account holds, in the asset's units.
	pub balance: u128,
}

#[cfg(test)]
mod tests;
