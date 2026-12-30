//! The balance of a purse, as three parts that sum to what the purse holds. It is
//! computed from one snapshot and never waits for a chain read.
//!
//! Every holding is in exactly one part. *Held back* is value the user could have
//! now by choosing a different policy. *Arriving* is value no choice makes
//! available sooner. A ready entry counts as spendable also when no unload token
//! is free. An operation that finds too few tokens is refused when it starts.

use super::{
	Asset, Exponent, PurseId, Snapshot,
	classification::{
		ClassifiedAsset, Selectability, WalletFacts, classify_purse, find_expected_coin,
	},
	ledger::AssetRecord,
	policy::RingOccupancy,
};

/// A purse's holdings, partitioned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct Balance {
	/// It can be spent now.
	pub spendable: u64,
	/// The policy keeps it back, to gain privacy.
	pub held_back: u64,
	/// It cannot be spent yet, whatever the policy says.
	pub arriving: u64,
}

/// The balance of `purse`.
pub fn balance(facts: WalletFacts<'_>, purse: PurseId) -> Balance {
	sum_buckets(&classify_purse(facts, purse))
}

fn sum_buckets(assets: &[ClassifiedAsset]) -> Balance {
	let mut balance = Balance::default();
	for asset in assets {
		let value = asset.record().exponent.value();
		match asset.selectability() {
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

/// The holdings of `purse`.
pub fn holdings(facts: WalletFacts<'_>, purse: PurseId) -> Holdings {
	let assets = classify_purse(facts, purse);
	let counted = assets.iter().filter(|asset| asset.selectability() != Selectability::Never);
	let rows = counted.map(|asset| build_holding(asset, facts)).collect();
	Holdings { balance: sum_buckets(&assets), rows }
}

fn build_holding(asset: &ClassifiedAsset, facts: WalletFacts<'_>) -> Holding {
	let is_ready = asset.selectability() == Selectability::Now;
	let AssetRecord { asset, exponent } = asset.record();
	let view = facts.view;
	let age = find_expected_coin(asset, view).map(|coin| coin.age);
	let quality_ring = find_source_entry(view, asset).and_then(|entry| view.entry_in_ring(&entry));
	let occupancy = quality_ring.map(|ring| ring.occupancy(facts.params.ring_size()));
	Holding {
		asset: *asset,
		exponent: *exponent,
		ready: is_ready,
		age,
		batch_unloaded: is_created_by_unload(view, asset) && age == Some(1),
		fungibility: occupancy.and_then(fungibility),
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

/// `round(100 · (I² − U²) / (I · L))`, as both shipped wallets compute it. `L` is the
/// size of a full ring, `I` how many members the ring includes, and `U` how many of
/// them are unloaded. Zero for an empty ring, and none while `U` is not known.
fn fungibility(ring: RingOccupancy) -> Option<u8> {
	let RingOccupancy { size, included, unloaded } = ring;
	let unloaded = unloaded?.min(included);
	if included == 0 {
		return Some(0);
	}
	let (size, included, unloaded) = (u64::from(size), u64::from(included), u64::from(unloaded));
	let numerator = 100 * (included * included - unloaded * unloaded);
	let denominator = included * size;
	let rounded = (2 * numerator + denominator) / (2 * denominator);
	Some(u8::try_from(rounded.min(100)).unwrap_or(100))
}

#[cfg(test)]
mod tests;
