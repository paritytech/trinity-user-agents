//! The balance of a purse, as three parts that sum to what the purse holds. It is
//! computed from one snapshot and never waits for a chain read.
//!
//! Every holding is in exactly one part. *Held back* is value the user could have
//! now by choosing a different policy. *Arriving* is value no choice makes
//! available sooner. A ready entry counts as spendable also when no unload token
//! is free. An operation that finds too few tokens is refused when it starts.

use super::{
	Asset, ChainParams, Exponent, PurseId, Snapshot,
	classification::{ClassifiedAsset, Selectability, classify_purse},
	ledger::AssetRecord,
	tokens::UnloadQuota,
};

/// A purse's holdings, partitioned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Balance {
	/// Selectable now, under the stored policy.
	pub spendable: u64,
	/// Unavailable on purpose, to gain privacy.
	pub held_back: u64,
	/// Unavailable by no one's choice.
	pub arriving: u64,
}

/// The balance of `purse` at `now`. `quota` is the unload quota of the current
/// period, or none while it is not known.
pub fn balance(
	view: &Snapshot,
	purse: PurseId,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Balance {
	sum_buckets(&classify_purse(view, purse, quota, now, params))
}

fn sum_buckets(assets: &[ClassifiedAsset]) -> Balance {
	let mut balance = Balance::default();
	for ClassifiedAsset { record, state } in assets {
		let value = record.exponent.value();
		match state.selectability {
			Selectability::Now => balance.spendable += value,
			Selectability::HeldBack(_) => balance.held_back += value,
			Selectability::Arriving(_) => balance.arriving += value,
			Selectability::Never => {},
		}
	}
	balance
}

/// A purse's balance and the rows behind it, from one snapshot, so a screen
/// that shows both never shows them disagreeing.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Holdings {
	/// The purse's balance.
	pub balance: Balance,
	/// One row per coin or entry the balance counts.
	pub rows: Vec<Holding>,
}

/// One coin or entry a balance counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Holding {
	/// The coin or entry, which identifies the row across changes.
	pub asset: Asset,
	/// Its denomination.
	pub exponent: Exponent,
	/// Selectable now; otherwise counted as held back or arriving.
	pub ready: bool,
	/// A coin's age as the chain last showed it; none for an entry, and for
	/// a coin not yet seen.
	pub age: Option<u32>,
	/// A coin this layer created by an unload that the chain marked as one
	/// of a batch, with an age of one.
	pub batch_unloaded: bool,
	/// How much of a ring's anonymity the row hides in, in percent: for an
	/// entry, its ring's; for a coin, the ring of the unload of this layer that
	/// it comes from, also through splits, transfers and reclaims. None when
	/// that ring, or its unloaded count, is unknown.
	pub fungibility: Option<u8>,
}

/// The holdings of `purse` at `now`, with `quota` as for [`balance`].
pub fn holdings(
	view: &Snapshot,
	purse: PurseId,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Holdings {
	let assets = classify_purse(view, purse, quota, now, params);
	let counted = assets.iter().filter(|asset| asset.state.selectability != Selectability::Never);
	let rows = counted.map(|asset| build_holding(asset, view, params)).collect();
	Holdings { balance: sum_buckets(&assets), rows }
}

fn build_holding(asset: &ClassifiedAsset, view: &Snapshot, params: &ChainParams) -> Holding {
	let ClassifiedAsset { record: AssetRecord { asset, exponent }, state } = asset;
	let age = view.coin_on_chain(asset).map(|coin| coin.age);
	let quality_ring = find_source_entry(view, asset).and_then(|entry| view.entry_in_ring(&entry));
	Holding {
		asset: *asset,
		exponent: *exponent,
		ready: state.selectability == Selectability::Now,
		age,
		batch_unloaded: is_created_by_unload(view, asset) && age == Some(1),
		fungibility: quality_ring
			.and_then(|ring| Some(fungibility(params.ring_size(), ring.included, ring.unloaded?))),
	}
}

/// The entry whose ring gives `asset` its quality. That is an entry itself, or
/// for a coin the first input of the unload it comes from.
///
/// The way back goes through splits, transfers and reclaims, so the change of a
/// payment keeps the quality of the coin that paid. None for a coin that comes
/// from no unload of this layer.
fn find_source_entry(view: &Snapshot, asset: &Asset) -> Option<Asset> {
	let mut sources =
		core::iter::successors(Some(*asset), |asset| first_input_of_creator(view, asset));
	sources.find(Asset::is_entry)
}

/// The first input of the transaction that creates `asset`.
fn first_input_of_creator(view: &Snapshot, asset: &Asset) -> Option<Asset> {
	view.registrations().creator(asset)?.assets.inputs.first().copied()
}

/// Whether `asset` is a coin that an unload of this layer creates.
fn is_created_by_unload(view: &Snapshot, asset: &Asset) -> bool {
	!asset.is_entry() && first_input_of_creator(view, asset).is_some_and(|input| input.is_entry())
}

/// `round(100 · (I² − U²) / (I · L))`, as both shipped wallets compute it,
/// with `U` clamped to `I`; zero for an empty ring or a ring of no capacity.
fn fungibility(capacity: u32, included: u32, unloaded: u32) -> u8 {
	if included == 0 || capacity == 0 {
		return 0;
	}
	let (capacity, included, unloaded) =
		(u64::from(capacity), u64::from(included), u64::from(unloaded.min(included)));
	let numerator = 100 * (included * included - unloaded * unloaded);
	let denominator = included * capacity;
	let rounded = (2 * numerator + denominator) / (2 * denominator);
	u8::try_from(rounded.min(100)).unwrap_or(100)
}

#[cfg(test)]
mod tests;
