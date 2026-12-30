//! Which coins the policy wants recycled, and how much of a purse that may make
//! unavailable.

use core::cmp::Reverse;

use super::{AssetClass, AssetState, ClassifiedAsset, CoinClass, Selectability, WalletFacts};
use crate::coinage::{Asset, Snapshot, ledger::AssetRecord};

/// The coins that the policy wants recycled now, in the order the recycling sweep takes
/// them. While the unload quota is not known, the sweep takes only those at the age cutoff.
/// `assets` are all assets of one purse.
///
/// None while the unload quota runs low. A quota that is not known is no evidence of
/// an exhausted one. Otherwise the available coins old enough to recycle, oldest
/// first, admitted while the purse's unavailable value is below the policy's share of
/// its total.
pub fn find_due_coins(assets: &[ClassifiedAsset], facts: WalletFacts<'_>) -> Vec<Asset> {
	let WalletFacts { view, quota, params, .. } = facts;
	if quota.is_some_and(|quota| quota.is_running_low(view, params)) {
		return Vec::new();
	}
	let policy = view.policy();
	let coins = find_coins_old_enough(assets, policy.recycle_age(params), view);
	admit_coins(&coins, purse_value(assets), policy.values().max_unavailable_share)
}

/// What a purse holds, in cents.
struct PurseValue {
	/// Every coin and entry that counts in the balance.
	total: u128,
	/// The part of it that is not there yet or that the policy keeps back.
	///
	/// It leaves out coins at the age cutoff or inside a chain lock, although they cannot
	/// be spent either. They can be due for recycling themselves, and [`admit_coins`]
	/// adds the value of each coin it takes. They would count twice.
	unavailable: u128,
}

fn purse_value(assets: &[ClassifiedAsset]) -> PurseValue {
	let mut purse_value = PurseValue { total: 0, unavailable: 0 };
	let counted = assets.iter().filter(|asset| asset.state.selectability != Selectability::Never);
	for ClassifiedAsset { record, state } in counted {
		let value = u128::from(record.exponent.value());
		purse_value.total += value;
		if is_unavailable(state) {
			purse_value.unavailable += value;
		}
	}
	purse_value
}

/// Whether an asset that counts in the balance uses up the recycling budget.
fn is_unavailable(state: &AssetState) -> bool {
	match &state.class {
		AssetClass::Coin(class) => *class == CoinClass::Minting,
		AssetClass::Entry(_) => state.selectability != Selectability::Now,
	}
}

/// The available coins of `assets` that are at least `recycle_at` old, the oldest
/// first. Of two coins with the same age, the lower asset comes first.
fn find_coins_old_enough(
	assets: &[ClassifiedAsset],
	recycle_at: u32,
	view: &Snapshot,
) -> Vec<AssetRecord> {
	let mut coins: Vec<(u32, AssetRecord)> = assets
		.iter()
		.filter(|asset| asset.state.class == AssetClass::Coin(CoinClass::Available))
		.filter_map(|asset| Some((view.coin_on_chain(&asset.record.asset)?.age, asset.record)))
		.filter(|(age, _)| *age >= recycle_at)
		.collect();
	coins.sort_by_key(|(age, record)| (Reverse(*age), record.asset));
	coins.into_iter().map(|(_, record)| record).collect()
}

/// The first of `coins` that fit the budget. A coin is admitted while less than
/// `max_share` percent of the purse is unavailable, so the last one may go past
/// it.
fn admit_coins(coins: &[AssetRecord], value: PurseValue, max_share: u8) -> Vec<Asset> {
	let cap = value.total * u128::from(max_share);
	let mut unavailable = value.unavailable;
	let mut due = Vec::new();
	for record in coins {
		if unavailable * 100 >= cap {
			break;
		}
		unavailable += u128::from(record.exponent.value());
		due.push(record.asset);
	}
	due
}
