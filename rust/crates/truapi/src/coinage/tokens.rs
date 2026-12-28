//! The free unload tokens: how many of the current period's the layer may still
//! spend.
//!
//! An unload costs one free token of the user's personhood credential. The chain
//! says how many tokens a period has and which are used, and the
//! [`UnloadQuotaTracker`] keeps its last answer. What this layer used since then
//! comes from the records that present a token.
//!
//! The start of an operation only counts tokens
//! ([`count_tokens_for_new_operation`]). Each build of an unload picks its own.

mod quota_tracker;

pub use quota_tracker::{UnloadQuotaSource, UnloadQuotaTracker};

use std::collections::BTreeSet;

use parity_scale_codec::{Decode, Encode};

use super::{Asset, ChainParams, Snapshot, registration::RecordFacts};
use crate::{
	durable::{DurableTxFailureKind, DurableTxStatus},
	runtime::personhood::PersonhoodCollection,
};

/// One unload token: a slot of the quota that a personhood collection has in a
/// period.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
pub struct TokenId {
	/// The collection whose key signs for the token.
	pub collection: PersonhoodCollection,
	/// The period.
	pub period: u32,
	/// The slot, that is the counter value, within the period.
	pub slot: u32,
}

/// The free unload tokens that the user has in one period, as the chain last
/// showed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnloadQuota {
	/// The collection the user is a member of.
	pub collection: PersonhoodCollection,
	/// The period.
	pub period: u32,
	/// How many tokens the collection gives each member in the period.
	pub tokens: u32,
	/// The slots of the tokens that are used.
	pub used: BTreeSet<u32>,
}

impl UnloadQuota {
	/// The tokens that can still be spent, the lowest slot first. The chain does not
	/// show them as used, and no record in `view` blocks them.
	pub fn free_tokens(&self, view: &Snapshot) -> impl Iterator<Item = TokenId> {
		let Self { collection, period, .. } = *self;
		(0..self.tokens)
			.filter(|slot| !self.used.contains(slot))
			.map(move |slot| TokenId { collection, period, slot })
			.filter(|token| !view.registrations().presenters(token).any(blocks_its_token))
	}
}

/// Whether the token that the record's last attempt presents may be used.
///
/// The answer is no once that attempt has ended without a dispatch. If it reached
/// the chain after all, the next read of the chain shows the token as used.
fn blocks_its_token(presenter: &RecordFacts) -> bool {
	match presenter.state.status {
		DurableTxStatus::Pending |
		DurableTxStatus::PendingSuccess { .. } |
		DurableTxStatus::FinalizedSuccess { .. } |
		DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed) => true,
		DurableTxStatus::PendingSubmission | DurableTxStatus::Failure(_) => false,
	}
}

/// The period that contains `now`, in Unix seconds.
pub fn token_period_number(now: u64, params: &ChainParams) -> u32 {
	let length = params.token_period().as_secs().max(1);
	u32::try_from(now / length).unwrap_or(u32::MAX)
}

/// How many tokens a new operation can count on: the free ones of `quota`, less
/// one for each unload that still waits to be built, whatever period it was
/// registered in. Zero while the quota is not known.
pub fn count_tokens_for_new_operation(quota: Option<&UnloadQuota>, view: &Snapshot) -> u32 {
	let free = quota.map_or(0, |quota| quota.free_tokens(view).count());
	let waiting = view.registrations().records().filter(|facts| is_waiting_unload(facts)).count();
	u32::try_from(free.saturating_sub(waiting)).unwrap_or(u32::MAX)
}

/// Whether a record will unload entries once an attempt is built for it.
fn is_waiting_unload(facts: &RecordFacts) -> bool {
	let unloads = facts.assets.inputs.iter().any(Asset::is_entry);
	unloads && facts.state.status == DurableTxStatus::PendingSubmission
}

/// Whether the free tokens are no more than the reserve, which stops the
/// recycling the policy asks for. An unknown quota is no evidence of an exhausted
/// one, so it is not running low.
pub fn is_running_low(quota: Option<&UnloadQuota>, view: &Snapshot, params: &ChainParams) -> bool {
	quota.is_some_and(|quota| {
		let reserve = quota.tokens * u32::from(params.config().reserve_share) / 100;
		quota.free_tokens(view).count() <= reserve as usize
	})
}

#[cfg(test)]
mod tests;
