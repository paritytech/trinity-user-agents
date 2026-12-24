//! E1 · Transaction planning: what an operation is asked to do, as an
//! ordered set of transactions, each with its call, its inputs, and the
//! outputs it creates and where.
//!
//! Planning is deterministic (invariant 5): outputs are listed in a fixed
//! order, and over-cap unload groups are cut at a fixed size.

use std::collections::BTreeMap;

use parity_scale_codec::{Decode, Encode};

use super::{
	Asset, ChainParams, CoinSecret, Exponent, PurseId, Snapshot,
	denominations::denominations,
	ledger::{AssetKind, EntryOnChain},
	record_params::Call,
	selection::Selection,
};
use crate::installation::InstallationId;

/// Where an operation delivers its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Destination {
	/// Fresh accounts of this purse.
	Purse(PurseId),
	/// Fresh accounts of the payer's purse, whose secrets are handed out.
	Export(PurseId),
	/// An account of the external asset.
	External([u8; 32]),
}

/// What an operation is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanInput {
	/// Spend a selection: B3's, or inputs a sweep or an offload phase chose.
	Spend {
		/// The inputs and what they deliver.
		selection: Selection,
		/// Where the value goes.
		to: Destination,
	},
	/// Claim peer coins, each named by the account its secret controls.
	Import {
		/// The coins' secrets.
		coins: Vec<CoinSecret>,
		/// The purse that receives them.
		into: PurseId,
	},
	/// Move marked coins of this layer back into fresh accounts.
	Reclaim {
		/// The coins.
		coins: Vec<Asset>,
		/// The purse that receives them.
		into: PurseId,
	},
	/// Load entries from an external account: a top-up.
	Load {
		/// The account that pays.
		from: [u8; 32],
		/// How many cents.
		amount: u64,
		/// The purse that receives the entries.
		into: PurseId,
	},
	/// Recycle coins into entries: a recycling sweep or an offload phase.
	Recycle {
		/// The coins.
		coins: Vec<Asset>,
		/// The purse that receives the entries.
		into: PurseId,
	},
	/// Register the current installation on chain.
	RegisterInstallation(InstallationId),
}

/// One output of a planned transaction: an asset the caller binds to a fresh
/// index (E3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct Output {
	/// A coin or an entry.
	pub kind: AssetKind,
	/// The purse it goes to.
	pub purse: PurseId,
	/// Its denomination.
	pub exponent: Exponent,
	/// It carries the delivered value rather than change.
	pub delivered: bool,
}

/// One planned transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
	/// Its call.
	pub call: Call,
	/// What it consumes.
	pub inputs: Vec<Asset>,
	/// What it creates.
	pub outputs: Vec<Output>,
}

/// An operation's transactions, and for an export the coins handed out as
/// they are, with no transaction (G1 invariant 5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
	/// The transactions, in order.
	pub transactions: Vec<Planned>,
	/// The coins an export hands out unchanged.
	pub handed_out: Vec<Asset>,
}

/// How many unload transactions [`plan`] produces for `input`: the tokens
/// the operation needs.
pub fn tokens_needed(input: &PlanInput, view: &Snapshot, params: &ChainParams) -> u32 {
	match input {
		PlanInput::Spend { selection, .. } => unload_groups(&selection.inputs, view, params).len() as u32,
		_ => 0,
	}
}

/// The transactions that carry out `input`.
pub fn plan(input: &PlanInput, view: &Snapshot, params: &ChainParams) -> Plan {
	match input {
		PlanInput::Spend { selection, to } => spend(selection, *to, view, params),
		PlanInput::Import { coins, into } => {
			let transactions = coins
				.iter()
				.filter_map(|secret| {
					let coin = Asset::PeerCoin(account_of(secret)?);
					let exponent = view.coin_on_chain(&coin).map(|coin| coin.exponent).or(Exponent::new(0))?;
					Some(transfer(coin, *into, exponent))
				})
				.collect();
			Plan { transactions, handed_out: Vec::new() }
		},
		PlanInput::Reclaim { coins, into } => {
			let transactions =
				coins.iter().filter_map(|coin| Some(transfer(*coin, *into, view.asset(coin)?.exponent))).collect();
			Plan { transactions, handed_out: Vec::new() }
		},
		PlanInput::Load { from, amount, into } => {
			let entries = denominations(*amount, params);
			let cap = params.max_load_entries().max(1) as usize;
			let transactions = entries
				.chunks(cap)
				.map(|chunk| Planned {
					call: Call::Load(*from),
					inputs: Vec::new(),
					outputs: chunk.iter().map(|exponent| output(AssetKind::Entry, *into, *exponent, true)).collect(),
				})
				.collect();
			Plan { transactions, handed_out: Vec::new() }
		},
		PlanInput::Recycle { coins, into } => {
			let transactions = coins
				.iter()
				.filter_map(|coin| {
					let exponent = view.asset(coin)?.exponent;
					Some(Planned {
						call: Call::Recycle,
						inputs: vec![*coin],
						outputs: vec![output(AssetKind::Entry, *into, exponent, true)],
					})
				})
				.collect();
			Plan { transactions, handed_out: Vec::new() }
		},
		PlanInput::RegisterInstallation(installation) => Plan {
			transactions: vec![Planned {
				call: Call::AppendRegistryRecord(*installation),
				inputs: Vec::new(),
				outputs: Vec::new(),
			}],
			handed_out: Vec::new(),
		},
	}
}

/// A spend's transactions: its splits, transfers of coins already in shape
/// and one unload per unload group (invariants 1 to 4).
fn spend(selection: &Selection, to: Destination, view: &Snapshot, params: &ChainParams) -> Plan {
	let source = selection.purse;
	let recycle_move =
		matches!(to, Destination::Purse(purse) if purse != source) && view.policy().move_through_recycler;
	let target = match to {
		Destination::Purse(purse) | Destination::Export(purse) => purse,
		Destination::External(_) => source,
	};
	let split_coins: Vec<Asset> = selection.splits.iter().map(|split| split.coin).collect();
	let whole: Vec<Asset> = selection
		.inputs
		.iter()
		.filter(|asset| matches!(asset, Asset::Coin { .. }) && !split_coins.contains(asset))
		.copied()
		.collect();
	let entries: Vec<Asset> =
		selection.inputs.iter().filter(|asset| matches!(asset, Asset::Entry { .. })).copied().collect();

	let mut wanted: BTreeMap<Exponent, usize> = BTreeMap::new();
	for exponent in &selection.outputs {
		*wanted.entry(*exponent).or_default() += 1;
	}
	for coin in &whole {
		if let Some(record) = view.asset(coin) &&
			let Some(count) = wanted.get_mut(&record.exponent)
		{
			*count = count.saturating_sub(1);
		}
	}

	let mut plan = Plan::default();
	for split in &selection.splits {
		let outputs = split
			.produce
			.iter()
			.map(|exponent| {
				let delivered = wanted.get_mut(exponent).is_some_and(|count| {
					let take = *count > 0;
					*count = count.saturating_sub(usize::from(take));
					take
				});
				let purse = if delivered { target } else { source };
				output(AssetKind::Coin, purse, *exponent, delivered)
			})
			.collect();
		plan.transactions.push(Planned {
			call: Call::Split,
			inputs: vec![split.coin],
			outputs,
		});
	}
	for coin in &whole {
		let Some(exponent) = view.asset(coin).map(|record| record.exponent) else { continue };
		match to {
			Destination::Export(_) => plan.handed_out.push(*coin),
			Destination::Purse(_) if recycle_move => plan.transactions.push(Planned {
				call: Call::Recycle,
				inputs: vec![*coin],
				outputs: vec![output(AssetKind::Entry, target, exponent, true)],
			}),
			Destination::Purse(_) | Destination::External(_) => plan.transactions.push(transfer(*coin, target, exponent)),
		}
	}

	let total_delivered: u64 = selection.outputs.iter().map(|exponent| exponent.value()).sum();
	let whole_delivered: u64 =
		whole.iter().filter_map(|coin| view.asset(coin)).map(|record| record.exponent.value()).sum();
	let split_delivered: u64 = plan
		.transactions
		.iter()
		.filter(|planned| planned.call == Call::Split)
		.flat_map(|planned| &planned.outputs)
		.filter(|output| output.delivered)
		.map(|output| output.exponent.value())
		.sum();
	let mut owed = total_delivered.saturating_sub(whole_delivered + split_delivered);
	for group in unload_groups(&entries, view, params) {
		let value: u64 = group.iter().filter_map(|entry| view.asset(entry)).map(|record| record.exponent.value()).sum();
		let delivered = value.min(owed);
		owed -= delivered;
		let change = value - delivered;
		let (call, delivered_kind) = match to {
			Destination::External(account) => (Call::UnloadToExternal(account), None),
			_ => (Call::UnloadToCoins, Some(AssetKind::Coin)),
		};
		let change_kind = if delivered_kind.is_none() { AssetKind::Entry } else { AssetKind::Coin };
		let mut outputs: Vec<Output> = match delivered_kind {
			Some(kind) => denominations(delivered, params).into_iter().map(|e| output(kind, target, e, true)).collect(),
			None => Vec::new(),
		};
		outputs.extend(denominations(change, params).into_iter().map(|e| output(change_kind, source, e, false)));
		plan.transactions.push(Planned {
			call,
			inputs: group,
			outputs,
		});
	}
	plan
}

/// The unload groups of `entries`: one ring at one revision, cut at the
/// unload cap, in the order of the entries' ring and then identity.
fn unload_groups(entries: &[Asset], view: &Snapshot, params: &ChainParams) -> Vec<Vec<Asset>> {
	let mut rings: BTreeMap<RingKey, Vec<Asset>> = BTreeMap::new();
	for entry in entries.iter().filter(|asset| matches!(asset, Asset::Entry { .. })) {
		let Some(record) = view.asset(entry) else { continue };
		let key = RingKey { exponent: record.exponent, ring: view.entry_in_ring(entry).map(EntryOnChain::ring_revision) };
		rings.entry(key).or_default().push(*entry);
	}
	let cap = params.max_unload_entries().max(1) as usize;
	rings
		.into_values()
		.flat_map(|mut members| {
			members.sort();
			members.chunks(cap).map(<[Asset]>::to_vec).collect::<Vec<_>>()
		})
		.collect()
}

/// One ring at one revision: entries of one exponent whose proofs verify
/// together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct RingKey {
	exponent: Exponent,
	ring: Option<(u32, u32)>,
}

fn transfer(coin: Asset, into: PurseId, exponent: Exponent) -> Planned {
	Planned {
		call: Call::Transfer,
		inputs: vec![coin],
		outputs: vec![output(AssetKind::Coin, into, exponent, true)],
	}
}

fn output(kind: AssetKind, purse: PurseId, exponent: Exponent, delivered: bool) -> Output {
	Output { kind, purse, exponent, delivered }
}

/// The account a coin secret controls; none for a secret that is not a
/// canonical sr25519 key, which G1 refuses before planning.
pub fn account_of(secret: &CoinSecret) -> Option<[u8; 32]> {
	schnorrkel::SecretKey::from_bytes(secret.as_bytes()).ok().map(|key| key.to_public().to_bytes())
}

#[cfg(test)]
mod tests;
