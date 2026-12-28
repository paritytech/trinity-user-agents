//! The free unload tokens: how many of the current period's the layer may still
//! spend.
//!
//! An unload costs one free token of the user's personhood credential. The chain
//! says how many tokens a period has and which are used, and the
//! [`UnloadQuotaTracker`] keeps its last answer. What this layer used since then
//! comes from the records that name a token.
//!
//! The start of an operation only counts tokens
//! ([`UnloadQuota::count_tokens_for_new_operation`]). Each build of an unload picks
//! its own.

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
	/// The period.
	pub period: u32,
	/// The tokens of the collection the user is a member of. None when no personhood
	/// ring holds the user, who then has no free token.
	pub member_tokens: Option<MemberTokens>,
}

/// The tokens that a personhood collection gives one of its members in a period.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberTokens {
	/// The collection.
	pub collection: PersonhoodCollection,
	/// How many tokens each member has in the period.
	pub allowance: u32,
	/// The slots whose token is used.
	pub used_slots: BTreeSet<u32>,
}

impl MemberTokens {
	/// The tokens of `period` that the chain does not show as used, the lowest slot
	/// first.
	fn unused_tokens(&self, period: u32) -> impl Iterator<Item = TokenId> {
		let collection = self.collection;
		(0..self.allowance)
			.filter(|slot| !self.used_slots.contains(slot))
			.map(move |slot| TokenId { collection, period, slot })
	}
}

impl UnloadQuota {
	/// The tokens that can still be spent, the lowest slot first. The chain does not
	/// show them as used, and no record in `view` may have used them.
	pub fn free_tokens(&self, view: &Snapshot) -> impl Iterator<Item = TokenId> {
		let unused = self.member_tokens.iter().flat_map(|tokens| tokens.unused_tokens(self.period));
		unused.filter(|token| {
			!view.registrations().records_with_token(token).any(may_have_used_token)
		})
	}

	/// How many tokens a new operation can count on: the free ones, less one for each
	/// unload that still waits to be built, whatever period it was registered in.
	pub fn count_tokens_for_new_operation(&self, view: &Snapshot) -> usize {
		let records = view.registrations().records();
		let waiting = records.filter(|facts| is_waiting_unload(facts)).count();
		self.free_tokens(view).count().saturating_sub(waiting)
	}

	/// Whether the free tokens are no more than the reserve, which stops the
	/// recycling the policy asks for.
	pub fn is_running_low(&self, view: &Snapshot, params: &ChainParams) -> bool {
		let allowance = self.member_tokens.as_ref().map_or(0, |tokens| tokens.allowance);
		let reserve = allowance * u32::from(params.config().reserve_share) / 100;
		self.free_tokens(view).count() <= reserve as usize
	}
}

/// Whether the last attempt of a record may have used its token.
///
/// An attempt that ended without a dispatch has not. If it reached the chain after
/// all, the next read of the chain shows the token as used.
fn may_have_used_token(facts: &RecordFacts) -> bool {
	match facts.state.status {
		DurableTxStatus::Pending |
		DurableTxStatus::PendingSuccess { .. } |
		DurableTxStatus::FinalizedSuccess { .. } |
		DurableTxStatus::Failure(DurableTxFailureKind::DispatchFailed) => true,
		DurableTxStatus::PendingSubmission |
		DurableTxStatus::Failure(
			DurableTxFailureKind::Expired |
			DurableTxFailureKind::Rejected |
			DurableTxFailureKind::Abandoned,
		) => false,
	}
}

/// Whether a record will unload entries once an attempt is built for it.
fn is_waiting_unload(facts: &RecordFacts) -> bool {
	let unloads = facts.assets.inputs.iter().any(Asset::is_entry);
	unloads && facts.state.status == DurableTxStatus::PendingSubmission
}

/// The period that contains `now`, in Unix seconds.
pub fn token_period_number(now: u64, params: &ChainParams) -> u32 {
	let length = params.token_period().as_secs().max(1);
	u32::try_from(now / length).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
