//! [`ChainQuotaSource`]: reads the user's unload quota from the People chain.

use std::{collections::BTreeSet, sync::Arc};

use subxt::utils::H256;

use super::{MemberTokens, PersonhoodSource, TokenId, UnloadQuota, UnloadQuotaSource};
use crate::{
	chain::StorageWatchError,
	coinage::{chain::PeopleChain, ledger::ReadFailed},
	runtime::{
		membership::{CollectionMember, RingVrfSignerError},
		personhood::{PersonhoodCollection, PersonhoodProofError, PersonhoodProver},
	},
};

/// Reads the quota at the best block.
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

	async fn read_at_best_block(&self, period: u32) -> Result<UnloadQuota, QuotaReadError> {
		let prover = self.personhood.prover().await.ok_or(QuotaReadError::KeysUnavailable)?;
		let best = self.people.coinage.heads().await?.best;
		let Some(collection) = self.find_collection(&prover, best.hash).await? else {
			return Ok(UnloadQuota::without_membership(period));
		};
		let limits = self.people.coinage.free_token_limits_at(best).await?;
		let allowance = match collection {
			PersonhoodCollection::People => limits.people,
			PersonhoodCollection::LitePeople => limits.lite_people,
		};
		let tokens = (0..allowance).map(|slot| TokenId::new(collection, period, slot)).collect();
		let used_slots = self.read_used_slots(&prover, best.hash, tokens).await?;
		let tokens = MemberTokens::new(collection, allowance, used_slots);
		Ok(UnloadQuota::of_member(period, tokens))
	}

	/// The strongest personhood collection with a ring that proves the user a member at
	/// the block `at`. None when no ring does.
	async fn find_collection(
		&self,
		prover: &PersonhoodProver<'_>,
		at: H256,
	) -> Result<Option<PersonhoodCollection>, QuotaReadError> {
		for collection in PersonhoodCollection::ALL {
			// The user has no key for a collection that they never joined.
			let Ok(signer) = prover.signer(collection) else { continue };
			let (rings, key) = (collection.ring_collection(), signer.member_key()?);
			let member = [CollectionMember { collection: rings, key }];
			let people = self.people.genesis;
			let found = self.people.members.member_inclusions(people, at, &member).await?;
			let inclusion = found.into_iter().flatten().next();
			if inclusion.is_some_and(|inclusion| inclusion.is_in_root(self.ring_page_size)) {
				return Ok(Some(collection));
			}
		}
		Ok(None)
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
	async fn read_quota(&self, period: u32) -> Result<UnloadQuota, ReadFailed> {
		self.read_at_best_block(period).await.map_err(|error| {
			tracing::warn!(%error, "the unload quota could not be read");
			ReadFailed
		})
	}
}

#[cfg(test)]
mod tests;
