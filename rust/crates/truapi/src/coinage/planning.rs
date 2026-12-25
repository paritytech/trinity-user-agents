//! E1 · Transaction planning: what an operation is asked to do, as an
//! ordered set of transactions, each with its call, its inputs, and the
//! outputs it creates and where.
//!
//! Planning is deterministic (invariant 5): outputs are listed in a fixed
//! order, and a spend's entries are always divided into the same unloads. No
//! plan names an unload token. It only says how many tokens it needs
//! ([`Plan::tokens_needed`]), and each build of an unload picks its own.

mod spend;
mod unloads;

use parity_scale_codec::{Decode, Encode};

use self::spend::plan_spend;
use super::{
	Asset, ChainParams, Exponent, PeerCoin, PurseId, Snapshot, denominations::denominations,
	ledger::AssetKind, record_params::Call, selection::Selection,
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
		/// The coins.
		coins: Vec<PeerCoin>,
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
pub struct PlannedTransaction {
	/// Its call.
	pub call: Call,
	/// What it consumes.
	pub inputs: Vec<Asset>,
	/// What it creates.
	pub outputs: Vec<Output>,
}

impl PlannedTransaction {
	/// A transfer of `coin` into a fresh account of `into`.
	fn transfer(coin: Asset, exponent: Exponent, into: PurseId) -> Self {
		let output = Output { kind: AssetKind::Coin, purse: into, exponent, delivered: true };
		Self { call: Call::Transfer, inputs: vec![coin], outputs: vec![output] }
	}

	/// A recycling of `coin` into a fresh entry of `into`.
	fn recycle(coin: Asset, exponent: Exponent, into: PurseId) -> Self {
		let output = Output { kind: AssetKind::Entry, purse: into, exponent, delivered: true };
		Self { call: Call::Recycle, inputs: vec![coin], outputs: vec![output] }
	}

	/// Whether it unloads entries, which costs one unload token.
	fn is_unload(&self) -> bool {
		matches!(self.call, Call::UnloadToCoins | Call::UnloadToExternal(_))
	}
}

/// An operation's transactions, and for an export the coins handed out as
/// they are, with no transaction (G1 invariant 5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
	/// The transactions, in order.
	pub transactions: Vec<PlannedTransaction>,
	/// The coins an export hands out unchanged.
	pub handed_out: Vec<Asset>,
}

impl Plan {
	/// How many free unload tokens the plan needs: one per unload transaction.
	pub fn tokens_needed(&self) -> u32 {
		let unloads = self.transactions.iter().filter(|planned| planned.is_unload()).count();
		u32::try_from(unloads).unwrap_or(u32::MAX)
	}

	/// Whether it neither makes a transaction nor hands out a coin.
	pub fn is_empty(&self) -> bool {
		self.transactions.is_empty() && self.handed_out.is_empty()
	}
}

/// The transactions that carry out `input`.
pub fn plan(input: &PlanInput, view: &Snapshot, params: &ChainParams) -> Plan {
	let transactions = match input {
		PlanInput::Spend { selection, to } => return plan_spend(selection, *to, view, params),
		PlanInput::Import { coins, into } => plan_import(coins, *into, view),
		PlanInput::Reclaim { coins, into } => {
			plan_moves(coins, *into, view, PlannedTransaction::transfer)
		},
		PlanInput::Recycle { coins, into } => {
			plan_moves(coins, *into, view, PlannedTransaction::recycle)
		},
		PlanInput::Load { from, amount, into } => plan_load(*from, *amount, *into, params),
		PlanInput::RegisterInstallation(installation) => vec![PlannedTransaction {
			call: Call::AppendRegistryRecord(*installation),
			inputs: Vec::new(),
			outputs: Vec::new(),
		}],
	};
	Plan { transactions, handed_out: Vec::new() }
}

/// The largest top-up, in cents. It is a million dollars.
///
/// A load creates a fixed number of entries of the largest denomination, so the
/// number of transactions grows with the amount. A product chooses the amount,
/// and an unlimited one would exhaust the memory of the device.
pub const LARGEST_LOAD: u64 = 100_000_000;

/// One transfer per peer coin. A coin that no block has shown yet counts as the
/// smallest denomination until F1 sees it (B1).
fn plan_import(coins: &[PeerCoin], into: PurseId, view: &Snapshot) -> Vec<PlannedTransaction> {
	coins
		.iter()
		.map(|coin| {
			let coin = Asset::PeerCoin(coin.account());
			let observed = view.coin_on_chain(&coin).map(|coin| coin.exponent);
			PlannedTransaction::transfer(coin, observed.unwrap_or(Exponent::SMALLEST), into)
		})
		.collect()
}

/// The transaction that `build` makes of each of this layer's `coins`.
fn plan_moves(
	coins: &[Asset],
	into: PurseId,
	view: &Snapshot,
	build: fn(Asset, Exponent, PurseId) -> PlannedTransaction,
) -> Vec<PlannedTransaction> {
	coins
		.iter()
		.filter_map(|coin| view.asset(coin))
		.map(|record| build(record.asset, record.exponent, into))
		.collect()
}

/// The loads that turn `amount` cents of `from` into entries, cut at the cap of
/// one load.
fn plan_load(
	from: [u8; 32],
	amount: u64,
	into: PurseId,
	params: &ChainParams,
) -> Vec<PlannedTransaction> {
	let entry = |exponent: &Exponent| Output {
		kind: AssetKind::Entry,
		purse: into,
		exponent: *exponent,
		delivered: true,
	};
	let cap = params.max_load_entries().max(1) as usize;
	denominations(amount, params)
		.chunks(cap)
		.map(|chunk| PlannedTransaction {
			call: Call::Load(from),
			inputs: Vec::new(),
			outputs: chunk.iter().map(entry).collect(),
		})
		.collect()
}

#[cfg(test)]
mod tests;
