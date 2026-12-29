//! The arguments of the pallet's calls, encoded by field name.
//!
//! A free token pays for every unload, so `max_fee` is always zero.

use std::collections::BTreeMap;

use subxt::ext::scale_encode::EncodeAsType;

use super::{AssemblyError, AssetKeys};
use crate::coinage::{Exponent, ledger::AssetRecord};

/// Splits the coin that signs.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct SplitArgs {
	pub split_into: Vec<SplitGroup>,
}

/// One group of a split's outputs: the exponent and the accounts that
/// receive a coin of it.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct SplitGroup(pub i8, pub Vec<[u8; 32]>);

/// Moves the coin that signs to another account.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct TransferArgs {
	pub to: [u8; 32],
}

/// Recycles the coin that signs into an entry.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct LoadWithCoinArgs {
	pub member_key: [u8; 32],
	pub proof_of_ownership: [u8; 64],
}

/// Whether a load may empty the account that pays. The layer always allows it.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum CodecPreservation {
	Expendable,
}

/// One entry of a load. Its `value` is an exponent.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct UnpaidLoadInput {
	pub preservation: CodecPreservation,
	pub value: i8,
	pub member_key: [u8; 32],
	pub proof_of_ownership: [u8; 64],
}

/// Loads entries from the external asset of the account that signs.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct UnpaidBatchArgs {
	pub instance_id: u32,
	pub items: Vec<UnpaidLoadInput>,
}

/// The arguments that every unload has.
pub struct UnloadArgs {
	/// The coinage instance.
	pub instance_id: u32,
	/// The alias of each entry.
	pub aliases: Vec<[u8; 32]>,
	/// The exponent of the entries.
	pub value: i8,
	/// The index of the ring that holds the entries.
	pub index: u32,
	/// The revision of that ring.
	pub revision: u32,
}

impl UnloadArgs {
	/// The arguments of an unload into the coins of `split_into`.
	pub fn into_coins(self, split_into: Vec<SplitGroup>) -> UnloadToCoinsArgs {
		let Self { instance_id, aliases, value, index, revision } = self;
		UnloadToCoinsArgs { instance_id, aliases, value, index, revision, split_into, max_fee: 0 }
	}

	/// The arguments of an unload that pays its whole value to `to`.
	pub fn into_external(self, to: [u8; 32]) -> UnloadToExternalArgs {
		let Self { instance_id, aliases, value, index, revision } = self;
		UnloadToExternalArgs { instance_id, aliases, value, index, revision, to, max_fee: 0 }
	}

	/// The arguments of an unload that pays `external_asset_amount` to `to` and
	/// loads the rest into the entries of `loaded_coins`.
	pub fn into_external_and_loaded(
		self,
		to: [u8; 32],
		external_asset_amount: u128,
		loaded_coins: Vec<(i8, [u8; 32])>,
	) -> UnloadToExternalAndLoadedArgs {
		let Self { instance_id, aliases, value, index, revision } = self;
		UnloadToExternalAndLoadedArgs {
			instance_id,
			aliases,
			value,
			index,
			revision,
			to,
			external_asset_amount,
			loaded_coins,
			max_fee: 0,
		}
	}
}

/// Unloads entries into coins.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct UnloadToCoinsArgs {
	pub instance_id: u32,
	pub aliases: Vec<[u8; 32]>,
	pub value: i8,
	pub index: u32,
	pub revision: u32,
	pub split_into: Vec<SplitGroup>,
	pub max_fee: u128,
}

/// Unloads entries and pays their whole value to an account.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct UnloadToExternalArgs {
	pub instance_id: u32,
	pub aliases: Vec<[u8; 32]>,
	pub value: i8,
	pub index: u32,
	pub revision: u32,
	pub to: [u8; 32],
	pub max_fee: u128,
}

/// Unloads entries, pays a part of their value to an account and loads the rest again.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct UnloadToExternalAndLoadedArgs {
	pub instance_id: u32,
	pub aliases: Vec<[u8; 32]>,
	pub value: i8,
	pub index: u32,
	pub revision: u32,
	pub to: [u8; 32],
	pub external_asset_amount: u128,
	pub loaded_coins: Vec<(i8, [u8; 32])>,
	pub max_fee: u128,
}

/// The accounts that receive the coins of `outputs`, grouped by exponent, the smallest
/// first.
pub fn group_split_outputs(
	outputs: &[AssetRecord],
	keys: &AssetKeys,
) -> Result<Vec<SplitGroup>, AssemblyError> {
	let mut groups: BTreeMap<Exponent, Vec<[u8; 32]>> = BTreeMap::new();
	for output in outputs {
		groups
			.entry(output.exponent)
			.or_default()
			.push(keys.coin_account(&output.asset)?);
	}
	let group = |(exponent, accounts): (Exponent, _)| SplitGroup(exponent.to_chain(), accounts);
	Ok(groups.into_iter().map(group).collect())
}
