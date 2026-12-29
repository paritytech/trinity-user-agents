//! Transaction planning. [`plan`] turns what an operation is asked to do into an
//! ordered list of transactions, each with its call, its inputs and the outputs it
//! creates.
//!
//! The same request on the same state always gives the same plan. A plan names no
//! unload token. It only says how many it needs ([`Plan::tokens_needed`]), and each
//! build of an unload picks its own.

mod spend;
mod unloads;

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;

use self::spend::plan_spend;
use super::{
	Asset, ChainParams, Exponent, PeerCoin, PurseId, Snapshot,
	denominations::denominations,
	ledger::{AssetKind, AssetRecord},
	record_params::Call,
	selection::Selection,
};

/// Where an operation delivers its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Destination {
	/// Fresh accounts of this purse.
	Purse(PurseId),
	/// Fresh accounts of the paying purse, whose secrets are handed out.
	Export,
	/// An account of the external asset.
	External(AccountId32),
}

/// What an operation is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanInput {
	/// Spend the assets of a selection.
	Spend {
		/// The inputs and what they deliver.
		selection: Selection,
		/// Where the value goes.
		to: Destination,
	},
	/// Claim the coins of a peer.
	Import {
		/// The coins, with their secrets.
		coins: Vec<PeerCoin>,
		/// The purse that receives them.
		into: PurseId,
	},
	/// Move coins of this layer whose secret was handed out back into fresh accounts.
	Reclaim {
		/// The coins.
		coins: Vec<Asset>,
		/// The purse that receives them.
		into: PurseId,
	},
	/// Load entries from an external account.
	TopUp {
		/// The account that pays.
		from: AccountId32,
		/// How many cents.
		amount: u64,
		/// The purse that receives the entries.
		into: PurseId,
	},
	/// Recycle coins into entries.
	Recycle {
		/// The coins.
		coins: Vec<Asset>,
		/// The purse that receives the entries.
		into: PurseId,
	},
}

/// One output of a planned transaction. The start allocates a fresh asset for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlannedOutput {
	/// A coin or an entry.
	pub kind: AssetKind,
	/// The purse it goes to.
	pub purse: PurseId,
	/// What it carries.
	pub value: OutputValue,
}

/// What an output carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputValue {
	/// A part of the value that the operation delivers, of this denomination.
	Delivered(Exponent),
	/// Change for the paying purse, of this denomination.
	Change(Exponent),
	/// The value of a coin that we claim from a peer. It has the denomination of the peer's
	/// coin. None while no block has shown that coin.
	ClaimedFromPeer(Option<Exponent>),
}

impl OutputValue {
	/// The denomination. None only for a coin claimed from a peer that no block has shown.
	pub fn exponent(&self) -> Option<Exponent> {
		match self {
			Self::Delivered(exponent) | Self::Change(exponent) => Some(*exponent),
			Self::ClaimedFromPeer(exponent) => *exponent,
		}
	}

	/// The denomination, if this is a part of the delivered value.
	pub fn delivered_exponent(&self) -> Option<Exponent> {
		match self {
			Self::Delivered(exponent) => Some(*exponent),
			Self::Change(_) | Self::ClaimedFromPeer(_) => None,
		}
	}
}

/// One planned transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedTransaction {
	/// Its call.
	pub call: Call,
	/// What it consumes.
	pub inputs: Vec<Asset>,
	/// What it creates.
	pub outputs: Vec<PlannedOutput>,
}

impl PlannedTransaction {
	/// A transfer of `coin` into a fresh account of `into`.
	fn transfer(coin: &AssetRecord, into: PurseId) -> Self {
		let value = OutputValue::Delivered(coin.exponent);
		let output = PlannedOutput { kind: AssetKind::Coin, purse: into, value };
		Self { call: Call::Transfer, inputs: vec![coin.asset], outputs: vec![output] }
	}

	/// A recycling of `coin` into a fresh entry of `into`.
	fn recycle(coin: &AssetRecord, into: PurseId) -> Self {
		let value = OutputValue::Delivered(coin.exponent);
		let output = PlannedOutput { kind: AssetKind::Entry, purse: into, value };
		Self { call: Call::Recycle, inputs: vec![coin.asset], outputs: vec![output] }
	}

	/// A transfer of the peer's `coin` into a fresh account of `into`.
	fn claim(coin: &PeerCoin, into: PurseId, view: &Snapshot) -> Self {
		let coin = Asset::PeerCoin(coin.account());
		let exponent = view.coin_on_chain(&coin).map(|on_chain| on_chain.exponent);
		let value = OutputValue::ClaimedFromPeer(exponent);
		let output = PlannedOutput { kind: AssetKind::Coin, purse: into, value };
		Self { call: Call::Transfer, inputs: vec![coin], outputs: vec![output] }
	}

	/// Whether it unloads entries, which costs one unload token.
	fn is_unload(&self) -> bool {
		matches!(self.call, Call::UnloadToCoins | Call::UnloadToExternal(_))
	}
}

/// What an operation does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
	/// The transactions, in order.
	pub transactions: Vec<PlannedTransaction>,
	/// The coins that an export hands out without a transaction, because they already
	/// have the right denomination. An export also hands out the coins that its
	/// transactions deliver.
	pub coins_exported_as_is: Vec<Asset>,
}

impl Plan {
	/// How many free unload tokens the plan needs: one per unload transaction.
	pub fn tokens_needed(&self) -> usize {
		self.transactions.iter().filter(|planned| planned.is_unload()).count()
	}

	/// Whether it neither makes a transaction nor hands out a coin.
	pub fn is_empty(&self) -> bool {
		self.transactions.is_empty() && self.coins_exported_as_is.is_empty()
	}
}

/// The plan that carries out `input`.
pub fn plan(input: &PlanInput, view: &Snapshot, params: &ChainParams) -> Plan {
	let transactions = match input {
		PlanInput::Spend { selection, to } => return plan_spend(selection, *to, view, params),
		PlanInput::Import { coins, into } => {
			coins.iter().map(|coin| PlannedTransaction::claim(coin, *into, view)).collect()
		},
		PlanInput::Reclaim { coins, into } => {
			let coins = find_asset_records(coins, view);
			coins.iter().map(|coin| PlannedTransaction::transfer(coin, *into)).collect()
		},
		PlanInput::Recycle { coins, into } => {
			let coins = find_asset_records(coins, view);
			coins.iter().map(|coin| PlannedTransaction::recycle(coin, *into)).collect()
		},
		PlanInput::TopUp { from, amount, into } => plan_top_up(*from, *amount, *into, params),
	};
	Plan { transactions, coins_exported_as_is: Vec::new() }
}

/// The records of `assets`. An asset whose denomination the ledger does not know is left
/// out, because the denomination of its output is not known then either.
fn find_asset_records(assets: &[Asset], view: &Snapshot) -> Vec<AssetRecord> {
	assets.iter().filter_map(|asset| view.asset(asset)).copied().collect()
}

/// The largest top-up, a million dollars.
///
/// One load creates a limited number of entries, so the number of transactions grows
/// with the amount. A product chooses the amount, and an unlimited one would exhaust
/// the memory of the device.
pub const LARGEST_TOP_UP_CENTS: u64 = 100_000_000;

/// The loads that turn `amount` cents of the account `from` into the fewest entries.
/// Each load creates as many of them as the chain allows in one transaction.
fn plan_top_up(
	from: AccountId32,
	amount: u64,
	into: PurseId,
	params: &ChainParams,
) -> Vec<PlannedTransaction> {
	let entry = |exponent: &Exponent| {
		let value = OutputValue::Delivered(*exponent);
		PlannedOutput { kind: AssetKind::Entry, purse: into, value }
	};
	let entries_per_load = params.max_load_entries().max(1) as usize;
	denominations(amount, params)
		.chunks(entries_per_load)
		.map(|chunk| PlannedTransaction {
			call: Call::Load(from),
			inputs: Vec::new(),
			outputs: chunk.iter().map(entry).collect(),
		})
		.collect()
}

#[cfg(test)]
mod tests;
