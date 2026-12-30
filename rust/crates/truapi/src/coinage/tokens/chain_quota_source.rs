//! [`ChainQuotaSource`]: reads the user's unload quota from the People chain.

use std::{collections::BTreeSet, sync::Arc};

use futures::{TryFutureExt, future::try_join};
use subxt::utils::H256;

use super::{MemberTokens, PersonhoodSource, TokenId, UnloadQuota, UnloadQuotaSource};
use crate::{
	chain::{HashAndNumber, StorageWatchError},
	coinage::{
		chain::{CoinageChainReader, FreeTokenLimits},
		ledger::ReadFailed,
	},
	runtime::personhood::{
		PersonhoodCollection, PersonhoodProofError, PersonhoodProver, RingSearch,
	},
};

/// Reads the quota of the person whose tokens pay for unloads.
pub struct ChainQuotaSource {
	chain: CoinageChainReader,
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
	/// The person's ring could not be read, or a key of the person could not be used.
	#[from]
	Personhood(PersonhoodProofError),
}

impl ChainQuotaSource {
	/// A source for the person of `personhood`, on a chain whose rings have
	/// `ring_page_size` keys on a page.
	pub fn new(
		chain: CoinageChainReader,
		personhood: Arc<dyn PersonhoodSource>,
		ring_page_size: u32,
	) -> Self {
		Self { chain, personhood, ring_page_size }
	}

	/// The quota of `period` at `block`. Requests that do not need each other's answers run
	/// side by side, because on a slow connection each one after the other counts.
	async fn read_quota_from_block(
		&self,
		block: HashAndNumber,
		period: u32,
	) -> Result<UnloadQuota, QuotaReadError> {
		let prover = self.personhood.prover().await.ok_or(QuotaReadError::KeysUnavailable)?;
		let search = RingSearch {
			members: &*self.chain.members,
			at: block.hash,
			ring_page_size: self.ring_page_size,
		};
		let find_ring = prover.find_strongest_ring(search).err_into();
		let (ring, limits) = try_join(find_ring, self.read_limits(block)).await?;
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
		Ok(self.chain.coinage.free_token_limits_at(block).await?)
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
		let consumed = self.chain.coinage.tokens_consumed_at(at, &identities).await?;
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
				None => self.chain.coinage.heads().await?.best,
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
