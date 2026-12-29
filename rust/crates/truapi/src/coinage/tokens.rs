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
//! its own from [`UnloadQuota::free_tokens`].

mod chain_quota_source;
mod early_read;
mod quota_tracker;

pub use chain_quota_source::ChainQuotaSource;
pub use early_read::keep_quota_known;
pub use quota_tracker::{UnloadQuotaSource, UnloadQuotaTracker};

use std::{collections::BTreeSet, sync::Weak};

use parity_scale_codec::{Decode, Encode};

use super::{Asset, ChainParams, Snapshot, registration::RecordFacts};
use crate::{
	durable::{DurableTxFailureKind, DurableTxStatus},
	runtime::personhood::{PersonhoodCollection, PersonhoodProofError, PersonhoodProver},
};

/// One unload token: a slot of the quota that a personhood collection has in a
/// period.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
pub struct TokenId {
	collection: PersonhoodCollection,
	period: u32,
	slot: u32,
}

/// What the context of every free token begins with.
const FREE_TOKEN_CONTEXT_PREFIX: &[u8; 24] = b"pop:polkadot.net/coinftk";

impl TokenId {
	/// The token of `collection` at `slot` in `period`.
	pub fn new(collection: PersonhoodCollection, period: u32, slot: u32) -> Self {
		Self { collection, period, slot }
	}

	/// The collection whose key signs for the token.
	pub fn collection(&self) -> PersonhoodCollection {
		self.collection
	}

	/// The period.
	pub fn period(&self) -> u32 {
		self.period
	}

	/// The slot, that is the counter value, within the period.
	pub fn slot(&self) -> u32 {
		self.slot
	}

	/// The context that a person proves the use of the token in.
	pub fn context(&self) -> [u8; 32] {
		let mut context = [0u8; 32];
		context[..24].copy_from_slice(FREE_TOKEN_CONTEXT_PREFIX);
		context[24..28].copy_from_slice(&self.period.to_le_bytes());
		context[28..].copy_from_slice(&self.slot.to_le_bytes());
		context
	}

	/// The alias that the chain lists once the person of `prover` has used the token.
	pub fn alias(&self, prover: &PersonhoodProver<'_>) -> Result<[u8; 32], PersonhoodProofError> {
		Ok(prover.signer(self.collection)?.alias(&self.context())?)
	}
}

/// The person whose free tokens pay for unloads.
#[async_trait::async_trait]
pub trait PersonhoodSource: Send + Sync {
	/// A prover over the person's keys, or none while they are unavailable.
	async fn prover(&self) -> Option<PersonhoodProver<'static>>;
}

#[async_trait::async_trait]
impl<Source: PersonhoodSource> PersonhoodSource for Weak<Source> {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		self.upgrade()?.prover().await
	}
}

/// The free unload tokens that the user has in one period, as the chain last
/// showed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnloadQuota {
	period: u32,
	/// The tokens of the collection the user is a member of. None when no personhood
	/// ring holds the user, who then has no free token.
	member_tokens: Option<MemberTokens>,
}

/// A ring of a personhood collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonhoodRing {
	/// The collection.
	pub collection: PersonhoodCollection,
	/// The index of the ring in it.
	pub index: u32,
}

/// The tokens that a personhood collection gives one of its members in a period.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberTokens {
	/// The ring that holds the member.
	ring: PersonhoodRing,
	/// How many tokens each member has in the period.
	allowance: u32,
	/// The slots whose token is used.
	used_slots: BTreeSet<u32>,
}

impl MemberTokens {
	/// The `allowance` tokens that the user has in a period as a member of `ring`, of which
	/// the chain lists those in `used_slots` as used.
	pub fn new(ring: PersonhoodRing, allowance: u32, used_slots: BTreeSet<u32>) -> Self {
		Self { ring, allowance, used_slots }
	}

	/// The tokens of `period` that the chain does not show as used, the lowest slot
	/// first.
	fn unused_tokens(&self, period: u32) -> impl Iterator<Item = TokenId> {
		let collection = self.ring.collection;
		(0..self.allowance)
			.filter(|slot| !self.used_slots.contains(slot))
			.map(move |slot| TokenId { collection, period, slot })
	}
}

impl UnloadQuota {
	/// The quota of a user who has `tokens` in `period`.
	pub fn of_member(period: u32, tokens: MemberTokens) -> Self {
		Self { period, member_tokens: Some(tokens) }
	}

	/// The quota in `period` of a user that no personhood ring holds.
	pub fn without_membership(period: u32) -> Self {
		Self { period, member_tokens: None }
	}

	/// Whether no personhood ring holds the user.
	pub fn is_without_membership(&self) -> bool {
		self.member_tokens.is_none()
	}

	/// The ring in which the user proves to be the holder of the tokens. None when no
	/// personhood ring holds the user.
	pub fn ring(&self) -> Option<PersonhoodRing> {
		self.member_tokens.as_ref().map(|tokens| tokens.ring)
	}

	/// Counts `picked`, which a build took from this quota, as used.
	fn mark_used(&mut self, picked: &[TokenId]) {
		if let Some(tokens) = &mut self.member_tokens {
			tokens.used_slots.extend(picked.iter().map(|token| token.slot));
		}
	}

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

/// When the period after the one that contains `now` begins, in Unix seconds.
pub fn next_period_start(now: u64, params: &ChainParams) -> u64 {
	let length = params.token_period().as_secs().max(1);
	(u64::from(token_period_number(now, params)) + 1).saturating_mul(length)
}

#[cfg(test)]
mod tests;
