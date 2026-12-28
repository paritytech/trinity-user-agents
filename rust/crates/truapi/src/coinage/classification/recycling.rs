//! Which coins the recycling sweep takes, and how much of a purse it may make
//! unavailable.

use core::cmp::Reverse;

use super::{CoinClass, Selectability, coin_class, entry_state};
use crate::coinage::{
	Asset, ChainParams, PurseId, Snapshot,
	ledger::AssetRecord,
	tokens::{self, UnloadQuota},
};

/// The coins of `purse` the recycling sweep takes now, in the order it takes
/// them.
///
/// None while the token supply runs low. Otherwise the available coins old
/// enough to recycle, oldest first, admitted while the purse's unavailable value
/// is below the policy's share of its total.
pub fn coins_due_for_recycling(
	view: &Snapshot,
	purse: PurseId,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Vec<Asset> {
	if tokens::is_running_low(quota, view, params) {
		return Vec::new();
	}
	let policy = view.policy();
	let value = purse_value(view, purse, now, params);
	let coins = find_coins_from_age(view, purse, policy.recycle_age(params));
	admit_coins(&coins, value, policy.values().max_unavailable_share)
}

/// What a purse holds, in cents.
struct PurseValue {
	/// Every coin and entry that counts in the balance.
	total: u128,
	/// The part of it that cannot be spent now. It leaves out coins at the age
	/// cutoff or inside a chain lock.
	unavailable: u128,
}

/// How an asset counts for the recycling budget.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BudgetRole {
	Available,
	Unavailable,
	/// It is in no bucket of the balance.
	Uncounted,
}

fn purse_value(view: &Snapshot, purse: PurseId, now: u64, params: &ChainParams) -> PurseValue {
	let mut purse_value = PurseValue { total: 0, unavailable: 0 };
	for record in view.assets(purse) {
		let value = u128::from(record.exponent.value());
		let role = budget_role(&record.asset, view, now, params);
		if role != BudgetRole::Uncounted {
			purse_value.total += value;
		}
		if role == BudgetRole::Unavailable {
			purse_value.unavailable += value;
		}
	}
	purse_value
}

fn budget_role(asset: &Asset, view: &Snapshot, now: u64, params: &ChainParams) -> BudgetRole {
	match asset {
		Asset::Coin { .. } => match coin_class(asset, view) {
			CoinClass::Available => BudgetRole::Available,
			CoinClass::Minting => BudgetRole::Unavailable,
			CoinClass::Exported |
			CoinClass::Void |
			CoinClass::Spent |
			CoinClass::InUse(_) |
			CoinClass::Gone => BudgetRole::Uncounted,
		},
		Asset::Entry { .. } => match entry_state(asset, view, now, params).selectability {
			Selectability::Now => BudgetRole::Available,
			Selectability::HeldBack(_) | Selectability::Arriving(_) => BudgetRole::Unavailable,
			Selectability::Never => BudgetRole::Uncounted,
		},
		Asset::PeerCoin(_) => BudgetRole::Uncounted,
	}
}

/// The available coins of `purse` that are at least `recycle_at` old, the
/// oldest first.
fn find_coins_from_age(view: &Snapshot, purse: PurseId, recycle_at: u32) -> Vec<AssetRecord> {
	let mut coins: Vec<(u32, AssetRecord)> = view
		.assets(purse)
		.filter_map(|record| Some((view.coin_on_chain(&record.asset)?.age, *record)))
		.filter(|(age, _)| *age >= recycle_at)
		.filter(|(_, record)| coin_class(&record.asset, view) == CoinClass::Available)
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
