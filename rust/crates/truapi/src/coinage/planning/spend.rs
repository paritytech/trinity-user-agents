//! A spend's transactions: its splits, moves of the coins already in shape, and
//! its unloads (invariants 1 to 4).

use std::collections::BTreeMap;

use super::{Destination, Output, Plan, PlannedTransaction, unloads::plan_unloads};
use crate::coinage::{
	Asset, ChainParams, Exponent, PurseId, Snapshot,
	ledger::{AssetKind, AssetRecord, total_value},
	record_params::Call,
	selection::Selection,
	unload_groups::UnloadTarget,
};

/// Where a spend takes its value from and where it goes.
#[derive(Clone, Copy)]
pub struct Route {
	/// The purse that pays, and that gets the change.
	pub source: PurseId,
	/// The destination.
	pub to: Destination,
}

impl Route {
	/// The purse that the delivered coins and entries belong to.
	fn target(&self) -> PurseId {
		match self.to {
			Destination::Purse(purse) | Destination::Export(purse) => purse,
			Destination::External(_) => self.source,
		}
	}

	/// The output for a coin of `exponent` that goes to the destination.
	pub fn delivered_coin(&self, exponent: Exponent) -> Output {
		Output { kind: AssetKind::Coin, purse: self.target(), exponent, delivered: true }
	}

	/// The output for a coin of `exponent` that the paying purse gets back.
	pub fn change_coin(&self, exponent: Exponent) -> Output {
		Output { kind: AssetKind::Coin, purse: self.source, exponent, delivered: false }
	}

	/// The output for change of `exponent` that goes back into the recycler.
	pub fn reloaded_entry(&self, exponent: Exponent) -> Output {
		Output { kind: AssetKind::Entry, purse: self.source, exponent, delivered: false }
	}

	/// What an unload turns the delivered value into.
	pub fn unload_target(&self) -> UnloadTarget {
		match self.to {
			Destination::Purse(_) | Destination::Export(_) => UnloadTarget::Coins,
			Destination::External(_) => UnloadTarget::ExternalAsset,
		}
	}

	/// Whether the value moves to another purse.
	fn leaves_purse(&self) -> bool {
		matches!(self.to, Destination::Purse(purse) if purse != self.source)
	}
}

/// The transactions that deliver the outputs of `selection` to `to`, and for an
/// export the coins handed out as they are.
pub fn plan_spend(
	selection: &Selection,
	to: Destination,
	view: &Snapshot,
	params: &ChainParams,
) -> Plan {
	let route = Route { source: selection.purse, to };
	let coins = whole_coins(selection, view);
	let mut transactions = plan_selected_splits(selection, &coins, &route);
	let delivered_by_coins = delivered_value(&transactions) + total_value(&coins);
	let requested: u64 = selection.outputs.iter().map(|exponent| exponent.value()).sum();
	let owed_by_entries = requested.saturating_sub(delivered_by_coins);

	let is_export = matches!(to, Destination::Export(_));
	let (handed_out, moved) = if is_export { (coins, Vec::new()) } else { (Vec::new(), coins) };
	transactions.extend(move_coins(&moved, &route, view));
	let entries = find_records(&selection.inputs, view, Asset::is_entry);
	transactions.extend(plan_unloads(&entries, owed_by_entries, &route, view, params));
	Plan { transactions, handed_out: handed_out.iter().map(|coin| coin.asset).collect() }
}

/// The coins of `selection` that no split consumes.
fn whole_coins(selection: &Selection, view: &Snapshot) -> Vec<AssetRecord> {
	let is_split = |coin: &Asset| selection.splits.iter().any(|split| split.coin == *coin);
	find_records(&selection.inputs, view, |asset| {
		matches!(asset, Asset::Coin { .. }) && !is_split(asset)
	})
}

/// The records of the `assets` that `filter` accepts.
fn find_records(
	assets: &[Asset],
	view: &Snapshot,
	filter: impl Fn(&Asset) -> bool,
) -> Vec<AssetRecord> {
	assets
		.iter()
		.filter(|asset| filter(asset))
		.filter_map(|asset| view.asset(asset))
		.copied()
		.collect()
}

/// What `transactions` deliver, in cents.
fn delivered_value(transactions: &[PlannedTransaction]) -> u64 {
	transactions
		.iter()
		.flat_map(|planned| &planned.outputs)
		.filter(|output| output.delivered)
		.map(|output| output.exponent.value())
		.sum()
}

/// One transaction per split of `selection`. A coin it creates is delivered
/// when the requested outputs still need its exponent after the `whole` coins,
/// and is change otherwise.
fn plan_selected_splits(
	selection: &Selection,
	whole: &[AssetRecord],
	route: &Route,
) -> Vec<PlannedTransaction> {
	let mut wanted = Wanted::new(&selection.outputs);
	for coin in whole {
		wanted.take(coin.exponent);
	}
	let mut planned = Vec::with_capacity(selection.splits.len());
	for split in &selection.splits {
		let outputs = split.produce.iter().map(|exponent| {
			let is_wanted = wanted.take(*exponent);
			if is_wanted { route.delivered_coin(*exponent) } else { route.change_coin(*exponent) }
		});
		let outputs: Vec<Output> = outputs.collect();
		planned.push(PlannedTransaction { call: Call::Split, inputs: vec![split.coin], outputs });
	}
	planned
}

/// The requested outputs that no coin was found for yet, counted by exponent.
struct Wanted(BTreeMap<Exponent, usize>);

impl Wanted {
	fn new(outputs: &[Exponent]) -> Self {
		let mut counts: BTreeMap<Exponent, usize> = BTreeMap::new();
		for exponent in outputs {
			*counts.entry(*exponent).or_default() += 1;
		}
		Self(counts)
	}

	/// Takes one output of `exponent`, and returns whether there was one.
	fn take(&mut self, exponent: Exponent) -> bool {
		match self.0.get_mut(&exponent) {
			Some(count) if *count > 0 => {
				*count -= 1;
				true
			},
			_ => false,
		}
	}
}

/// One transaction per coin that is spent as it is: a transfer, or a recycling
/// when the value moves to another purse and the policy moves it through the
/// recycler (A4).
fn move_coins(coins: &[AssetRecord], route: &Route, view: &Snapshot) -> Vec<PlannedTransaction> {
	let through_recycler = route.leaves_purse() && view.policy().values().move_through_recycler;
	let build =
		if through_recycler { PlannedTransaction::recycle } else { PlannedTransaction::transfer };
	coins
		.iter()
		.map(|coin| build(coin.asset, coin.exponent, route.target()))
		.collect()
}
