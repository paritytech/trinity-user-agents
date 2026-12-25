//! D1 · Unload-token supply: which of the period's free unload tokens the
//! layer may still spend.
//!
//! Unloading recycler entries costs one free token of the user's personhood
//! credential per unload transaction. A token's state is read from the
//! records that present it and from what F1 observed; nothing stores it.
//!
//! The start of an operation only counts tokens ([`count_tokens_for_new_operation`]). Each build
//! of an unload picks its own from [`Supply::free_tokens`].

use super::{
	Asset, ChainParams, Snapshot,
	ledger::{ReadOutcome, Subject, TokenId, UnloadAllowance},
	registration::RecordFacts,
};
use crate::durable::{DurableTxFailureKind, DurableTxStatus};

/// Whether a token identity has been spent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenState {
	/// Some transaction presenting it reached the chain, whether or not its
	/// dispatch succeeded, or the chain shows it consumed.
	Applied,
	/// No submitted transaction presents it, and none that did reached the
	/// chain.
	NotApplied,
	/// A submitted transaction presents it, and its outcome is not known yet.
	/// It blocks the token as `Applied` does.
	Unknown,
}

/// The current period's supply of free tokens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supply {
	/// The period.
	pub period: u32,
	/// The tokens of a period, as F1 last read them for the user's
	/// collection; none before the first read.
	pub allowance: Option<UnloadAllowance>,
	/// The free tokens below which recycling the policy asks for stops
	/// (invariant 2).
	pub reserve: u32,
	/// Each slot's state, by slot.
	pub states: Vec<TokenState>,
}

impl Supply {
	/// The free tokens, the lowest slot first.
	pub fn free_tokens(&self) -> impl Iterator<Item = TokenId> {
		let tokens = self
			.allowance
			.into_iter()
			.flat_map(|allowance| tokens_of_period(allowance, self.period));
		let is_free = |(_, state): &(TokenId, &TokenState)| **state == TokenState::NotApplied;
		tokens.zip(&self.states).filter(is_free).map(|(token, _)| token)
	}

	/// How many slots are free.
	pub fn free_count(&self) -> usize {
		self.free_tokens().count()
	}
}

/// The period that contains `now`, in Unix seconds.
pub fn token_period_number(now: u64, params: &ChainParams) -> u32 {
	let length = params.token_period().as_secs().max(1);
	u32::try_from(now / length).unwrap_or(u32::MAX)
}

/// When the period after the one that contains `now` begins, in Unix seconds.
pub fn next_period_start(now: u64, params: &ChainParams) -> u64 {
	let length = params.token_period().as_secs().max(1);
	(u64::from(token_period_number(now, params)) + 1).saturating_mul(length)
}

/// A token identity's state, from the records that present it, their
/// statuses, and F1's observation.
pub fn token_state(token: TokenId, view: &Snapshot) -> TokenState {
	if is_observed_consumed(token, view) {
		return TokenState::Applied;
	}
	let mut state = TokenState::NotApplied;
	for presenter in view.registrations().presenters(&token) {
		match presenter.state.status {
			DurableTxStatus::PendingSuccess { .. } |
			DurableTxStatus::FinalizedSuccess { .. } |
			DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed) => return TokenState::Applied,
			DurableTxStatus::Pending => state = TokenState::Unknown,
			// The attempt that presented the token has ended. If it reached the
			// chain, F1 observes the token consumed.
			DurableTxStatus::PendingSubmission | DurableTxStatus::Failure(_) => {},
		}
	}
	state
}

/// Whether the last value read shows that the chain records the token as
/// consumed.
fn is_observed_consumed(token: TokenId, view: &Snapshot) -> bool {
	let observation = view.observation(&Subject::Token(token));
	let value = observation.and_then(|observation| observation.value.as_ref());
	matches!(value, Some(ReadOutcome::Token { consumed: true }))
}

/// The supply of the period that contains `now`.
pub fn supply(now: u64, view: &Snapshot, params: &ChainParams) -> Supply {
	let period = token_period_number(now, params);
	let allowance = view.unload_allowance();
	let slots = allowance.map_or(0, |allowance| allowance.tokens);
	let reserve = slots * u32::from(params.config().reserve_share) / 100;
	let tokens = allowance.into_iter().flat_map(|allowance| tokens_of_period(allowance, period));
	let states = tokens.map(|token| token_state(token, view)).collect();
	Supply { period, allowance, reserve, states }
}

/// Every token identity that `allowance` gives in `period`, by slot.
pub fn tokens_of_period(allowance: UnloadAllowance, period: u32) -> impl Iterator<Item = TokenId> {
	let UnloadAllowance { collection, tokens } = allowance;
	(0..tokens).map(move |slot| TokenId { collection, period, slot })
}

/// How many tokens a new operation can count on: the free slots of the period
/// that contains `now`, less one for each unload that still waits to be built,
/// whatever period it was registered in (invariant 1). Zero before the
/// allowance was read.
pub fn count_tokens_for_new_operation(now: u64, view: &Snapshot, params: &ChainParams) -> u32 {
	let free = supply(now, view, params).free_count();
	let waiting = view.registrations().records().filter(|facts| is_waiting_unload(facts)).count();
	u32::try_from(free.saturating_sub(waiting)).unwrap_or(u32::MAX)
}

/// Whether a record will unload entries once an attempt is built for it.
fn is_waiting_unload(facts: &RecordFacts) -> bool {
	let unloads = facts.assets.inputs.iter().any(Asset::is_entry);
	unloads && facts.state.status == DurableTxStatus::PendingSubmission
}

/// Whether the free tokens are no more than the reserve, which stops the
/// recycling the policy asks for (invariant 2). An allowance not yet read
/// is not evidence of an exhausted one, so it is not running low.
pub fn is_running_low(supply: &Supply) -> bool {
	supply.allowance.is_some() && supply.free_count() <= supply.reserve as usize
}

#[cfg(test)]
mod tests;
