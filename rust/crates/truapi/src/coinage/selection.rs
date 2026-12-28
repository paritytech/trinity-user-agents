//! Which assets an operation consumes to produce an amount.
//!
//! Selection reads classifications, never the policy. It tries four strategies,
//! first over the inputs usable now and then over all inputs, in an order fixed
//! by who asked for the spend: spend coins that already sum to the amount, split
//! coins, unload recycler entries, or spend every coin and unload entries for the
//! rest. Every tie is broken by exponent, then by the age of a
//! coin, then by the asset's own identity, so two implementations choose the
//! same assets.
//!
//! Only an asset that the best block shows is ever taken, so no transaction is
//! built on an output that may never exist.

mod candidates;
mod strategies;

use self::{
	candidates::{Candidate, Candidates, candidates_value, find_candidates},
	strategies::{Outcome, Pool, UnloadLimits},
};
use super::{
	Asset, ChainParams, Exponent, Initiator, PurseId, Snapshot,
	denominations::denominations,
	tokens::{UnloadQuota, count_tokens_for_new_operation},
	unload_groups::UnloadTarget,
};

/// How much to select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
	/// This many cents.
	Amount(u64),
	/// Every asset of the purse that the request may take: a drain.
	Everything,
}

/// Which kinds of asset may be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forms {
	/// Coins and entries.
	Any,
	/// Entries only: an offload's offboarding phase.
	EntriesOnly,
}

impl Forms {
	/// What the unloads of such a selection turn the entries into.
	fn unload_target(self) -> UnloadTarget {
		match self {
			Self::Any => UnloadTarget::Coins,
			Self::EntriesOnly => UnloadTarget::ExternalAsset,
		}
	}
}

/// What to select from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectRequest {
	/// The purse, already resolved.
	pub purse: PurseId,
	/// How much.
	pub want: Want,
	/// Which kinds.
	pub forms: Forms,
	/// Who asked for the spend, which fixes the order of the strategies; none
	/// for a move between two purses.
	pub initiator: Option<Initiator>,
	/// Held-back inputs count as usable now.
	pub held_back: bool,
}

/// The assets an operation consumes, and what it delivers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
	/// The purse selected from.
	pub purse: PurseId,
	/// The inputs, in the order chosen.
	pub inputs: Vec<Asset>,
	/// The coins to split.
	pub splits: Vec<CoinSplit>,
	/// The denominations delivered to the destination.
	pub outputs: Vec<Exponent>,
}

/// A coin to split, and what it is split into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoinSplit {
	/// The coin.
	pub coin: Asset,
	/// The exponents of the coins it becomes.
	pub produce: Vec<Exponent>,
}

/// Why nothing was selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum SelectError {
	/// The purse's value, counting what it may take now or later, does not
	/// cover the request.
	#[display("insufficient funds: {available} cents available")]
	InsufficientFunds {
		/// What the purse may take now or later.
		available: u64,
	},
	/// The request needs entries, and too few tokens are free to unload them.
	#[display("no unload token is free")]
	NoUnloadToken,
}

/// Chooses inputs from `request.purse` for `request.want`. `quota` is the unload
/// quota of the current period. While it is not known, an amount that needs
/// entries is refused.
pub fn select(
	view: &Snapshot,
	request: SelectRequest,
	quota: Option<&UnloadQuota>,
	now: u64,
	params: &ChainParams,
) -> Result<Selection, SelectError> {
	let candidates = find_candidates(view, &request, quota, now, params);
	let Want::Amount(amount) = request.want else {
		return Ok(drain(request.purse, &candidates.all(), params));
	};
	let unload_limits = UnloadLimits {
		free_tokens: count_tokens_for_new_operation(quota, view) as usize,
		target: request.forms.unload_target(),
		view,
		params,
	};
	select_amount(amount, &request, candidates, unload_limits)
}

/// Covers `amount` from the candidates usable now, or else from all of them.
fn select_amount(
	amount: u64,
	request: &SelectRequest,
	candidates: Candidates,
	unload_limits: UnloadLimits<'_>,
) -> Result<Selection, SelectError> {
	let all = candidates.all();
	let available = candidates_value(&all);
	let mut refusal = SelectError::InsufficientFunds { available };
	if available < amount {
		return Err(refusal);
	}
	for candidates in [candidates.usable_now, all] {
		match Pool::new(candidates, unload_limits).cover(amount, request.initiator) {
			Outcome::Selected(choice) => return Ok(choice.into_selection(request.purse)),
			Outcome::ShortOfTokens => refusal = SelectError::NoUnloadToken,
			Outcome::Uncovered => {},
		}
	}
	Err(refusal)
}

/// A drain: every candidate, coins transferred as they are and entries
/// unloaded into the fewest coins of their value.
fn drain(purse: PurseId, all: &[Candidate], params: &ChainParams) -> Selection {
	let (entries, coins): (Vec<Candidate>, Vec<Candidate>) =
		all.iter().copied().partition(|candidate| candidate.record.asset.is_entry());
	let unloaded = denominations(candidates_value(&entries), params);
	Selection {
		purse,
		inputs: all.iter().map(|candidate| candidate.record.asset).collect(),
		splits: Vec::new(),
		outputs: coins.iter().map(|coin| coin.record.exponent).chain(unloaded).collect(),
	}
}

#[cfg(test)]
mod tests;
