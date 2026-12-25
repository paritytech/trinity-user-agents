//! Which coins the recycling sweep takes, and how much of a purse it may make
//! unavailable.

use core::cmp::Reverse;

use super::{CoinClass, Selectability, coin_class, entry_state};
use crate::coinage::{
	Asset, ChainParams, PrivacyPolicy, PurseId, RecycleAge, Snapshot, ledger::AssetRecord,
	policy::effective, tokens,
};

/// The coins of `purse` the recycling sweep takes now, in the order it takes
/// them: none while the token supply runs low; otherwise the available coins
/// old enough to recycle, oldest first, admitted while the purse's
/// unavailable value is below the policy's share of its total.
pub fn recycle_due(view: &Snapshot, purse: PurseId, now: u64, params: &ChainParams) -> Vec<Asset> {
	if tokens::is_running_low(&tokens::supply(now, view, params)) {
		return Vec::new();
	}
	let policy = effective(view.policy(), params);
	let RecycleAge::Age(recycle_at) = policy.recycle_at else { return Vec::new() };
	let value = purse_value(view, purse, &policy, now, params);
	let coins = find_coins_from_age(view, purse, recycle_at);
	admit_coins(&coins, value, policy.max_unavailable_share)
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
enum Share {
	Available,
	Unavailable,
	/// It is in no bucket of the balance.
	Uncounted,
}

fn purse_value(
	view: &Snapshot,
	purse: PurseId,
	policy: &PrivacyPolicy,
	now: u64,
	params: &ChainParams,
) -> PurseValue {
	let mut purse_value = PurseValue { total: 0, unavailable: 0 };
	for record in view.assets(purse) {
		let value = u128::from(record.exponent.value());
		let share = asset_share(&record.asset, view, policy, now, params);
		if share != Share::Uncounted {
			purse_value.total += value;
		}
		if share == Share::Unavailable {
			purse_value.unavailable += value;
		}
	}
	purse_value
}

fn asset_share(
	asset: &Asset,
	view: &Snapshot,
	policy: &PrivacyPolicy,
	now: u64,
	params: &ChainParams,
) -> Share {
	match asset {
		Asset::Coin { .. } => match coin_class(asset, view) {
			CoinClass::Available => Share::Available,
			CoinClass::Minting => Share::Unavailable,
			CoinClass::Exported |
			CoinClass::Void |
			CoinClass::Spent |
			CoinClass::InUse(_) |
			CoinClass::Gone => Share::Uncounted,
		},
		Asset::Entry { .. } => match entry_state(asset, view, policy, now, params).selectability {
			Selectability::Now => Share::Available,
			Selectability::HeldBack(_) | Selectability::Arriving(_) => Share::Unavailable,
			Selectability::Never => Share::Uncounted,
		},
		Asset::PeerCoin(_) => Share::Uncounted,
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

/// The first of `coins` that fit the budget: a coin is admitted while less than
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
