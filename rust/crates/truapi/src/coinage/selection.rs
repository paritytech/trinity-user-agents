//! B3 · Selection: which assets an operation consumes to produce an amount.
//!
//! Selection reads classifications, never the policy (invariant 1). It
//! tries four strategies, first over the inputs usable now and then over all
//! inputs (invariant 5), in an order fixed by who asked for the spend
//! (invariant 2): spend coins that already sum to the amount, reshape coins
//! through A5's plan, unload recycler entries, or spend every coin and unload
//! entries for the rest. Every tie is broken by exponent, then by the age of a
//! coin, then by the asset's own identity, so two implementations choose the
//! same assets.
//!
//! Only an asset that the best block shows is ever taken, so no transaction is
//! built on an output that may never exist.

mod candidates;
mod strategies;

use self::{
	candidates::{Candidate, find_candidates, is_entry, total_value},
	strategies::{Outcome, Pool},
};
use super::{
	Asset, ChainParams, Exponent, Initiator, PurseId, Snapshot, denominations::denominations,
	tokens::free_for_new,
};

/// How much to select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
	/// This many cents.
	Amount(u64),
	/// Every asset the purse holds that is not `Never`: a drain.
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
	/// The coins to split (A5).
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

/// Why nothing was selected (invariant 4).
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

/// Chooses inputs from `request.purse` for `request.want`.
pub fn select(
	view: &Snapshot,
	request: SelectRequest,
	now: u64,
	params: &ChainParams,
) -> Result<Selection, SelectError> {
	let candidates = find_candidates(view, &request, now, params);
	let all = candidates.all();
	let Want::Amount(amount) = request.want else {
		return Ok(drain(request.purse, &all, params));
	};
	let available = total_value(&all);
	let mut refusal = SelectError::InsufficientFunds { available };
	if available < amount {
		return Err(refusal);
	}
	let free_tokens = free_for_new(now, view, params) as usize;
	for candidates in [candidates.usable_now, all] {
		match Pool::new(candidates, free_tokens, params).cover(amount, request.initiator) {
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
		all.iter().copied().partition(|candidate| is_entry(&candidate.asset));
	let unloaded = denominations(total_value(&entries), params);
	Selection {
		purse,
		inputs: all.iter().map(|candidate| candidate.asset).collect(),
		splits: Vec::new(),
		outputs: coins.iter().map(|coin| coin.exponent).chain(unloaded).collect(),
	}
}

#[cfg(test)]
mod tests;
