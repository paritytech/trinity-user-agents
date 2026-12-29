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
	candidates::{Candidate, candidates_value, find_candidates},
	strategies::{Outcome, Pool, UnloadLimits},
};
use super::{
	Asset, ChainParams, Exponent, Initiator, PurseId, classification::WalletFacts,
	denominations::denominations, unload_groups::UnloadTarget,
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

/// Who asked for a spend, or what it is for. It fixes the order of the strategies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpendKind {
	/// The user asked for it.
	User,
	/// A product asked for it.
	Product,
	/// It moves value between two purses.
	PurseMove,
}

impl From<Initiator> for SpendKind {
	fn from(initiator: Initiator) -> Self {
		match initiator {
			Initiator::User => Self::User,
			Initiator::Product => Self::Product,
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
	/// Who asked for the spend, or what it is for.
	pub kind: SpendKind,
	/// Whether it may take value that the policy keeps back. Such inputs then count as
	/// usable now.
	pub may_take_held_back: bool,
}

/// The assets an operation consumes, and what it delivers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
	purse: PurseId,
	inputs: Vec<Asset>,
	splits: Vec<CoinSplit>,
	outputs: Vec<Exponent>,
}

impl Selection {
	/// The selection of whole assets of `purse`, none of which is split, that delivers
	/// `outputs`. For a caller that has chosen the assets itself.
	pub fn of_whole_assets(purse: PurseId, inputs: Vec<Asset>, outputs: Vec<Exponent>) -> Self {
		Self { purse, inputs, splits: Vec::new(), outputs }
	}

	/// The purse selected from.
	pub fn purse(&self) -> PurseId {
		self.purse
	}

	/// The inputs, in the order chosen.
	pub fn inputs(&self) -> &[Asset] {
		&self.inputs
	}

	/// The coins to split.
	pub fn splits(&self) -> &[CoinSplit] {
		&self.splits
	}

	/// What is delivered to the destination.
	///
	/// For the coins these are the denominations that the destination gets. For the entries
	/// only the sum counts. The planning divides them into unloads, and that decides which
	/// coins are created.
	pub fn outputs(&self) -> &[Exponent] {
		&self.outputs
	}
}

/// A coin to split, and what it is split into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoinSplit {
	coin: Asset,
	produce: Vec<Exponent>,
}

impl CoinSplit {
	/// The coin.
	pub fn coin(&self) -> Asset {
		self.coin
	}

	/// The exponents of the coins it becomes.
	pub fn produce(&self) -> &[Exponent] {
		&self.produce
	}
}

/// Why nothing was selected.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum SelectError {
	/// The request is for an amount of zero, which no selection can pay.
	#[display("the amount is zero")]
	ZeroAmount,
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
///
/// While the unload quota is not known, entries are selected as if enough tokens were
/// free. The build of the unload reads the tokens itself, and it waits when it finds
/// none.
pub fn select(facts: WalletFacts<'_>, request: SelectRequest) -> Result<Selection, SelectError> {
	match request.want {
		Want::Amount(0) => Err(SelectError::ZeroAmount),
		Want::Amount(amount) => select_amount(amount, &request, facts),
		Want::Everything => {
			let candidates = find_candidates(facts, &request);
			Ok(drain(request.purse, &candidates.all(), facts.params))
		},
	}
}

/// Covers `amount` from the candidates usable now, or else from all of them.
fn select_amount(
	amount: u64,
	request: &SelectRequest,
	facts: WalletFacts<'_>,
) -> Result<Selection, SelectError> {
	let candidates = find_candidates(facts, request);
	let all = candidates.all();
	let available = candidates_value(&all);
	let mut refusal = SelectError::InsufficientFunds { available };
	if available < amount {
		return Err(refusal);
	}
	let unload_limits = UnloadLimits {
		free_tokens: facts.quota.map(|quota| quota.count_tokens_for_new_operation(facts.view)),
		target: request.forms.unload_target(),
	};
	// A spend that takes a locked coin has to wait, so it takes one only when the assets
	// usable now do not cover the amount.
	let usable_now = Pool::new(candidates.usable_now(), unload_limits, facts);
	let with_locked_coins = Pool::new(all, unload_limits, facts);
	for pool in [usable_now, with_locked_coins] {
		match pool.cover(amount, request.kind) {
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
		all.iter().copied().partition(Candidate::is_entry);
	let unloaded = denominations(candidates_value(&entries), params);
	let inputs = all.iter().map(|candidate| candidate.record().asset).collect();
	let outputs = coins.iter().map(|coin| coin.record().exponent).chain(unloaded).collect();
	Selection::of_whole_assets(purse, inputs, outputs)
}

#[cfg(test)]
mod tests;
