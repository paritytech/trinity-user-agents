//! The free unload tokens of the user (D1): how many a period has, and which of
//! them are used.

use super::round::Round;
use crate::{
	chain::StorageWatchError,
	coinage::{
		assembly::{DerivedKeys, PublicKeyName, token_alias},
		ledger::{ReadOutcome, Subject, TokenId, UnloadAllowance},
		tokens::{token_period_number, tokens_of_period},
	},
	runtime::{
		membership::{CollectionMember, MemberInclusion},
		personhood::{PersonhoodCollection, PersonhoodProver},
	},
};

impl Round<'_> {
	/// The allowance of the user's personhood collection, and the state of each token
	/// of the current period. Nothing while no ring holds the user, or while their
	/// keys are unavailable.
	///
	/// The allowance follows the unload fee, so every block reads it.
	pub async fn read_token_supply(&self, derived: &DerivedKeys) -> Vec<(Subject, ReadOutcome)> {
		let Some(prover) = self.deps.personhood.prover().await else { return Vec::new() };
		let collection = match self.find_collection(&prover).await {
			Ok(Some(collection)) => collection,
			Ok(None) => return Vec::new(),
			Err(_) => return vec![(Subject::UnloadAllowance, ReadOutcome::Failed)],
		};
		let read = self.read_allowance(collection).await;
		let allowance = read.or(self.stored_allowance(collection));
		let read = read.map_or(ReadOutcome::Failed, ReadOutcome::UnloadAllowance);
		let mut reads = vec![(Subject::UnloadAllowance, read)];
		if let Some(allowance) = allowance {
			reads.extend(self.read_tokens(&prover, derived, allowance).await);
		}
		reads
	}

	/// The strongest personhood collection with a ring that proves the user a member
	/// at the best block.
	async fn find_collection(
		&self,
		prover: &PersonhoodProver<'_>,
	) -> Result<Option<PersonhoodCollection>, StorageWatchError> {
		let member = |collection: &PersonhoodCollection| {
			let key = prover.signer(*collection).ok()?.member_key().ok()?;
			Some((*collection, CollectionMember { collection: collection.ring_collection(), key }))
		};
		let (collections, members): (Vec<PersonhoodCollection>, Vec<CollectionMember>) =
			PersonhoodCollection::ALL.iter().filter_map(member).unzip();
		let (people, at) = (self.deps.people_genesis, self.heads.best.hash);
		let inclusions = self.deps.members.member_inclusions(people, at, &members).await?;
		let page_size = self.params.config().ring_page_size;
		let is_member = |inclusion: Option<MemberInclusion>| {
			inclusion.is_some_and(|inclusion| inclusion.is_in_root(page_size))
		};
		let mut found = collections.into_iter().zip(inclusions);
		Ok(found
			.find(|(_, inclusion)| is_member(*inclusion))
			.map(|(collection, _)| collection))
	}

	/// The allowance of `collection` at the best block. None when the read failed.
	async fn read_allowance(&self, collection: PersonhoodCollection) -> Option<UnloadAllowance> {
		let limits = self.deps.chain.free_token_limits_at(self.heads.best).await.ok()?;
		let tokens = match collection {
			PersonhoodCollection::People => limits.people,
			PersonhoodCollection::LitePeople => limits.lite_people,
		};
		Some(UnloadAllowance { collection, tokens })
	}

	/// The allowance that an earlier round stored for `collection`.
	fn stored_allowance(&self, collection: PersonhoodCollection) -> Option<UnloadAllowance> {
		self.view
			.unload_allowance()
			.filter(|allowance| allowance.collection == collection)
	}

	/// Whether the best block lists each token of the current period as used.
	async fn read_tokens(
		&self,
		prover: &PersonhoodProver<'_>,
		derived: &DerivedKeys,
		allowance: UnloadAllowance,
	) -> Vec<(Subject, ReadOutcome)> {
		let period = token_period_number(self.now, self.params);
		let identity = |token: TokenId| {
			let name = PublicKeyName::TokenAlias(token);
			let alias = derived.key(name, || token_alias(prover, token)).ok()?;
			Some((Subject::Token(token), (token.period, alias)))
		};
		let (tokens, identities): (Vec<Subject>, Vec<(u32, [u8; 32])>) =
			tokens_of_period(allowance, period).filter_map(identity).unzip();
		let consumed = self.deps.chain.tokens_consumed_at(self.heads.best.hash, &identities).await;
		let reads: Vec<ReadOutcome> = match consumed {
			Ok(consumed) => {
				consumed.into_iter().map(|consumed| ReadOutcome::Token { consumed }).collect()
			},
			Err(_) => vec![ReadOutcome::Failed; tokens.len()],
		};
		tokens.into_iter().zip(reads).collect()
	}
}
