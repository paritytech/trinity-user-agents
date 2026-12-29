//! [`ChainQuotaSource`]: reads the user's unload quota from the People chain.

use std::{collections::BTreeSet, sync::Arc};

use futures::future::{try_join, try_join_all};
use subxt::utils::H256;

use super::{
	MemberTokens, PersonhoodRing, PersonhoodSource, TokenId, UnloadQuota, UnloadQuotaSource,
};
use crate::{
	chain::{HashAndNumber, StorageWatchError},
	coinage::{
		chain::{FreeTokenLimits, PeopleChain},
		ledger::ReadFailed,
	},
	runtime::{
		membership::{CollectionMember, MemberInclusion, RingVrfSignerError},
		personhood::{PersonhoodCollection, PersonhoodProofError, PersonhoodProver},
	},
};

/// Reads the quota of the person whose tokens pay for unloads.
pub struct ChainQuotaSource {
	people: PeopleChain,
	personhood: Arc<dyn PersonhoodSource>,
	/// How many keys one page of a personhood ring lists.
	ring_page_size: u32,
}

/// Why the quota is not known.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
enum QuotaReadError {
	/// Nobody is signed in, for example.
	#[display("the personhood keys are unavailable")]
	#[from(skip)]
	KeysUnavailable,
	/// The chain could not be read.
	#[from]
	Chain(StorageWatchError),
	/// A key could not be used.
	#[from(PersonhoodProofError, RingVrfSignerError)]
	Key(PersonhoodProofError),
}

impl ChainQuotaSource {
	/// A source for the person of `personhood`, on a chain whose rings have
	/// `ring_page_size` keys on a page.
	pub fn new(
		people: PeopleChain,
		personhood: Arc<dyn PersonhoodSource>,
		ring_page_size: u32,
	) -> Self {
		Self { people, personhood, ring_page_size }
	}

	/// The quota of `period` at `block`. Requests that do not need each other's answers run
	/// side by side, because on a slow connection each one after the other counts.
	async fn read_quota_from_block(
		&self,
		block: HashAndNumber,
		period: u32,
	) -> Result<UnloadQuota, QuotaReadError> {
		let prover = self.personhood.prover().await.ok_or(QuotaReadError::KeysUnavailable)?;
		let (ring, limits) =
			try_join(self.find_ring(&prover, block.hash), self.read_limits(block)).await?;
		let Some(ring) = ring else { return Ok(UnloadQuota::without_membership(period)) };
		let allowance = match ring.collection {
			PersonhoodCollection::People => limits.people,
			PersonhoodCollection::LitePeople => limits.lite_people,
		};
		let token = |slot| TokenId::new(ring.collection, period, slot);
		let tokens = (0..allowance).map(token).collect();
		let used_slots = self.read_used_slots(&prover, block.hash, tokens).await?;
		let tokens = MemberTokens::new(ring, allowance, used_slots);
		Ok(UnloadQuota::of_member(period, tokens))
	}

	async fn read_limits(&self, block: HashAndNumber) -> Result<FreeTokenLimits, QuotaReadError> {
		Ok(self.people.coinage.free_token_limits_at(block).await?)
	}

	/// The ring that proves the user a member at the block `at`, in the strongest personhood
	/// collection that has one. None when no ring does.
	async fn find_ring(
		&self,
		prover: &PersonhoodProver<'_>,
		at: H256,
	) -> Result<Option<PersonhoodRing>, QuotaReadError> {
		let strongest_first = PersonhoodCollection::ALL;
		let rings =
			strongest_first.map(|collection| self.find_ring_in_collection(collection, prover, at));
		let found = try_join_all(rings).await?;
		Ok(found.into_iter().flatten().next())
	}

	/// The same in `collection` alone.
	async fn find_ring_in_collection(
		&self,
		collection: PersonhoodCollection,
		prover: &PersonhoodProver<'_>,
		at: H256,
	) -> Result<Option<PersonhoodRing>, QuotaReadError> {
		// The user has no key for a collection that they never joined.
		let Ok(signer) = prover.signer(collection) else { return Ok(None) };
		let collection_id = collection.ring_collection();
		let member = [CollectionMember { collection: collection_id, key: signer.member_key()? }];
		let people = self.people.genesis;
		let inclusions = self.people.members.member_inclusions(people, at, &member).await?;
		let inclusion = inclusions.into_iter().flatten().next();
		Ok(match inclusion.filter(|inclusion| inclusion.is_in_root(self.ring_page_size)) {
			Some(MemberInclusion::Included { ring, .. }) => {
				Some(PersonhoodRing { collection, index: ring.ring_index })
			},
			Some(MemberInclusion::Onboarding | MemberInclusion::Suspended) | None => None,
		})
	}

	/// The slots of those `tokens` that the block `at` lists as used.
	async fn read_used_slots(
		&self,
		prover: &PersonhoodProver<'_>,
		at: H256,
		tokens: Vec<TokenId>,
	) -> Result<BTreeSet<u32>, QuotaReadError> {
		let identity = |token: &TokenId| Ok((token.period(), token.alias(prover)?));
		let identities: Vec<(u32, [u8; 32])> =
			tokens.iter().map(identity).collect::<Result<_, PersonhoodProofError>>()?;
		let consumed = self.people.coinage.tokens_consumed_at(at, &identities).await?;
		let used = tokens.iter().zip(consumed).filter(|(_, is_consumed)| *is_consumed);
		Ok(used.map(|(token, _)| token.slot()).collect())
	}
}

#[async_trait::async_trait]
impl UnloadQuotaSource for ChainQuotaSource {
	async fn read_quota(
		&self,
		period: u32,
		block: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		let read = async {
			let block = match block {
				Some(block) => block,
				None => self.people.coinage.heads().await?.best,
			};
			self.read_quota_from_block(block, period).await
		};
		read.await.map_err(|error| {
			tracing::warn!(%error, "the unload quota could not be read");
			ReadFailed
		})
	}
}

#[cfg(test)]
mod tests;
