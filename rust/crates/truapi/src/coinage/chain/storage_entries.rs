//! The storage entries that the layer reads, with the parts of their values it
//! needs.

use subxt::{
	ext::scale_value::Value,
	storage::{DynamicAddress, dynamic},
	utils::AccountId32,
};

use super::{
	PALLET,
	stored_values::{
		StoredAccount, StoredAliasState, StoredAssetAccount, StoredCoin, StoredInstance, StoredLock,
	},
};

/// `Coinage.CoinsByOwner[account]`: the coin at an account.
pub fn coin_entry() -> DynamicAddress<(AccountId32,), StoredCoin> {
	dynamic(PALLET, "CoinsByOwner")
}

/// `Coinage.LockedCoins[account]`: the lock on the coin at an account.
pub fn coin_lock_entry() -> DynamicAddress<(AccountId32,), StoredLock> {
	dynamic(PALLET, "LockedCoins")
}

/// `Coinage.RecyclersCoinToRecycler[member]`: the instance and the exponent that
/// a member key was loaded under.
pub fn loaded_member_entry() -> DynamicAddress<([u8; 32],), (u32, i8)> {
	dynamic(PALLET, "RecyclersCoinToRecycler")
}

/// `Coinage.RecyclerAliasStates[(instance, exponent, ring, alias)]`: the state of
/// an alias in a ring.
pub fn alias_state_entry() -> DynamicAddress<(u32, i8, u32, [u8; 32]), StoredAliasState> {
	dynamic(PALLET, "RecyclerAliasStates")
}

/// `Coinage.RecyclersUnloadedCount[((instance, exponent, ring))]`: how many
/// aliases of a ring are unloaded.
pub fn unloaded_count_entry() -> DynamicAddress<((u32, i8, u32),), u32> {
	dynamic(PALLET, "RecyclersUnloadedCount")
}

/// `Coinage.ConsumedFreeUnloadTokens[(period, alias)]`: there once the free token
/// is consumed.
pub fn consumed_token_entry() -> DynamicAddress<(u32, [u8; 32]), Value> {
	dynamic(PALLET, "ConsumedFreeUnloadTokens")
}

/// `Coinage.Instances[instance]`: the record of a coinage instance.
pub fn instance_entry() -> DynamicAddress<(u32,), StoredInstance> {
	dynamic(PALLET, "Instances")
}

/// `System.Account[account]`: the state of an account.
pub fn account_entry() -> DynamicAddress<(AccountId32,), StoredAccount> {
	dynamic("System", "Account")
}

/// `Assets.Account[(asset, account)]`: what an account holds of an asset.
pub fn asset_account_entry() -> DynamicAddress<(Value, AccountId32), StoredAssetAccount> {
	dynamic("Assets", "Account")
}
