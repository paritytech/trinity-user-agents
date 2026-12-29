//! The transactions of a spend: its splits, the moves of the coins that need no
//! split, and its unloads.

use std::collections::BTreeMap;

use super::{
	Destination, OutputValue, Plan, PlannedOutput, PlannedTransaction, find_asset_records,
	unloads::plan_unloads,
};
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
	source: PurseId,
	to: Destination,
}

impl Route {
	/// Where the value goes.
	pub fn destination(&self) -> Destination {
		self.to
	}

	/// The purse that the delivered coins and entries belong to. The coins of an export
	/// stay in the paying purse until the payee claims them. An external spend takes only
	/// entries, and the chain pays its value out, so it delivers neither.
	fn receiving_purse(&self) -> PurseId {
		match self.to {
			Destination::Purse(purse) => purse,
			Destination::Export | Destination::External(_) => self.source,
		}
	}

	/// A coin of `exponent` that goes to the destination.
	pub fn delivered_coin(&self, exponent: Exponent) -> PlannedOutput {
		let value = OutputValue::Delivered(exponent);
		PlannedOutput { kind: AssetKind::Coin, purse: self.receiving_purse(), value }
	}

	/// Change of `exponent` that the paying purse gets back as a coin.
	pub fn change_coin(&self, exponent: Exponent) -> PlannedOutput {
		let value = OutputValue::Change(exponent);
		PlannedOutput { kind: AssetKind::Coin, purse: self.source, value }
	}

	/// Change of `exponent` that the paying purse gets back as an entry.
	pub fn change_entry(&self, exponent: Exponent) -> PlannedOutput {
		let value = OutputValue::Change(exponent);
		PlannedOutput { kind: AssetKind::Entry, purse: self.source, value }
	}

	/// What an unload turns the delivered value into.
	pub fn unload_target(&self) -> UnloadTarget {
		match self.to {
			Destination::Purse(_) | Destination::Export => UnloadTarget::Coins,
			Destination::External(_) => UnloadTarget::ExternalAsset,
		}
	}

	/// Whether the value moves to another purse.
	fn goes_to_other_purse(&self) -> bool {
		matches!(self.to, Destination::Purse(purse) if purse != self.source)
	}
}

/// The plan that delivers the outputs of `selection` to `to`.
///
/// The coins deliver what they can, and the entries are unloaded for the rest. For
/// example, a payment of 27 cents takes a coin of 8 cents and an entry of 32 cents. The
/// coin delivers 8 cents, and the unload of the entry delivers the other 19 and gives 13
/// cents of change. An export hands out the coins that need no split, and every other
/// spend moves them.
pub fn plan_spend(
	selection: &Selection,
	to: Destination,
	view: &Snapshot,
	params: &ChainParams,
) -> Plan {
	let route = Route { source: selection.purse(), to };
	let whole_coins = find_whole_coins(selection, view);
	let splits = plan_selected_splits(selection, &whole_coins, &route);

	let delivered_by_coins = delivered_value(&splits) + total_value(&whole_coins);
	let owed_by_entries = requested_value(selection).saturating_sub(delivered_by_coins);
	let mut entries = find_asset_records(selection.inputs(), view);
	entries.retain(|record| record.asset.is_entry());
	let unloads = plan_unloads(&entries, owed_by_entries, &route, view, params);

	let (coins_exported_as_is, moves) = match to {
		Destination::Export => (whole_coins.iter().map(|coin| coin.asset).collect(), Vec::new()),
		Destination::Purse(_) | Destination::External(_) => {
			(Vec::new(), move_coins(&whole_coins, &route, view))
		},
	};
	let transactions = splits.into_iter().chain(moves).chain(unloads).collect();
	Plan { transactions, coins_exported_as_is }
}

/// The coins of `selection` that no split consumes.
fn find_whole_coins(selection: &Selection, view: &Snapshot) -> Vec<AssetRecord> {
	let is_split = |coin: &Asset| selection.splits().iter().any(|split| split.coin() == *coin);
	let mut coins = find_asset_records(selection.inputs(), view);
	coins.retain(|record| !record.asset.is_entry() && !is_split(&record.asset));
	coins
}

/// What `selection` has to deliver, in cents.
///
/// For the part that the entries pay, only this sum counts. [`plan_unloads`] divides it
/// among the unloads, and each one creates the fewest coins for its share.
fn requested_value(selection: &Selection) -> u64 {
	selection.outputs().iter().map(|exponent| exponent.value()).sum()
}

/// What `transactions` deliver, in cents.
fn delivered_value(transactions: &[PlannedTransaction]) -> u64 {
	transactions
		.iter()
		.flat_map(|planned| &planned.outputs)
		.filter_map(|output| output.value.delivered_exponent())
		.map(|exponent| exponent.value())
		.sum()
}

/// One transaction per split of `selection`. A coin it creates is delivered
/// when the requested outputs still need its exponent after the `whole_coins`,
/// and is change otherwise.
fn plan_selected_splits(
	selection: &Selection,
	whole_coins: &[AssetRecord],
	route: &Route,
) -> Vec<PlannedTransaction> {
	let mut wanted = WantedOutputs::new(selection.outputs());
	for coin in whole_coins {
		wanted.take(coin.exponent);
	}
	let mut planned = Vec::with_capacity(selection.splits().len());
	for split in selection.splits() {
		let outputs = split.produce().iter().map(|exponent| {
			let is_wanted = wanted.take(*exponent);
			if is_wanted { route.delivered_coin(*exponent) } else { route.change_coin(*exponent) }
		});
		let outputs: Vec<PlannedOutput> = outputs.collect();
		planned.push(PlannedTransaction { call: Call::Split, inputs: vec![split.coin()], outputs });
	}
	planned
}

/// The requested outputs that no coin was found for yet, counted by exponent.
struct WantedOutputs(BTreeMap<Exponent, usize>);

impl WantedOutputs {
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

/// One transaction per coin that is spent as it is. It is a transfer, or a recycling
/// when the value moves to another purse and the policy moves it through the recycler.
fn move_coins(coins: &[AssetRecord], route: &Route, view: &Snapshot) -> Vec<PlannedTransaction> {
	let through_recycler =
		route.goes_to_other_purse() && view.policy().values().move_through_recycler;
	let plan_move =
		if through_recycler { PlannedTransaction::recycle } else { PlannedTransaction::transfer };
	coins.iter().map(|coin| plan_move(coin, route.receiving_purse())).collect()
}
