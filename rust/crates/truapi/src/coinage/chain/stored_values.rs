//! What the coinage pallet stores, decoded into the layer's types.

use subxt::{
	dynamic::At,
	ext::{
		scale_decode::DecodeAsType,
		scale_value::{Value, ValueDef},
	},
};

use super::{AliasState, ChainCoin, PALLET};
use crate::chain::{StorageEntryName, StorageWatchError};

/// The pallet's storage of each alias's lock or unload.
pub const ALIAS_STATES: &str = "RecyclerAliasStates";

/// A coin as `CoinsByOwner` stores it, without its lock.
#[derive(DecodeAsType)]
#[decode_as_type(crate_path = "subxt::ext::scale_decode")]
pub struct StoredCoin {
	instance_id: u32,
	value: i8,
	age: u16,
}

impl StoredCoin {
	/// The coin with the lock that `LockedCoins` stores for its owner.
	pub fn with_lock(self, lock: Option<&Value>) -> ChainCoin {
		let locked_until = lock.and_then(|lock| number_in_field(lock, "until"));
		ChainCoin {
			instance: self.instance_id,
			value: self.value,
			age: self.age,
			locked_until: locked_until.map(|until| until as u64),
		}
	}
}

/// The unsigned number in the named field of a composite value.
pub fn number_in_field(value: &Value, field: &str) -> Option<u128> {
	value.at(field).and_then(Value::as_u128)
}

/// The count that a stored value holds: zero without one, and the largest
/// `u32` for a larger one.
pub fn count_or_zero(stored: Option<&Value>) -> u32 {
	let count = stored.and_then(Value::as_u128).unwrap_or(0);
	u32::try_from(count).unwrap_or(u32::MAX)
}

/// The alias state that `stored` holds. Fails when the value is not one, so it
/// is never taken for a free alias.
pub fn decode_alias_state(stored: &Value) -> Result<AliasState, StorageWatchError> {
	alias_state(stored).ok_or_else(|| {
		let entry = StorageEntryName { pallet: PALLET.to_owned(), entry: ALIAS_STATES.to_owned() };
		let reason = "a stored value is not an AliasState".to_owned();
		StorageWatchError::Incompatible { entry, reason }
	})
}

/// An alias's state, from the pallet's `AliasState`; none when the value is
/// not one, such as a lock without its end.
fn alias_state(state: &Value) -> Option<AliasState> {
	match variant_name(state)? {
		"Unloaded" => Some(AliasState::Unloaded),
		"Locked" => {
			let until = number_in_field(state.at(0)?, "until")?;
			Some(AliasState::Locked(u64::try_from(until).ok()?))
		},
		_ => None,
	}
}

/// The variant name of an enum value.
fn variant_name(value: &Value) -> Option<&str> {
	match &value.value {
		ValueDef::Variant(variant) => Some(variant.name.as_str()),
		_ => None,
	}
}
