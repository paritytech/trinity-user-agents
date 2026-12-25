//! Stands in for what the plug-ins get from the rest of the core: the seed, the
//! person and the People chain.

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::{HashMap, HashSet};

use futures::executor::block_on;
use parking_lot::Mutex;
use subxt::utils::H256;
use zeroize::Zeroizing;

use crate::{
	chain::{HashAndNumber, Heads, StorageWatchError},
	chain_runtime::RuntimeFailure,
	coinage::{
		assembly::token_alias,
		chain::{AliasState, ChainCoin, CoinageChain, FreeTokenLimits, recycler_collection},
		ledger::TokenId,
		plugins::{PersonhoodSource, Seed},
	},
	runtime::{
		membership::{
			BEST_BLOCK, GENESIS, MemberInclusion, MembersChain, MembersReadError, MembersReader,
			RingCollectionId, RingExponent, RingSnapshot, RingState, RingVrfPublicKey,
			RingVrfSigner, included_member_in_collection, ring_in_collection, signer_with_entropy,
		},
		personhood::{
			CollectionCandidate, FixedPersonhoodKeys, PersonhoodCollection, PersonhoodProver,
		},
	},
};

/// The entropy that the plug-in and observation tests derive their keys from.
pub const ENTROPY: [u8; 16] = [3; 16];

/// A seed that always gives [`ENTROPY`].
pub struct FixedSeed;

impl Seed for FixedSeed {
	fn entropy(&self) -> Option<Zeroizing<Vec<u8>>> {
		Some(Zeroizing::new(ENTROPY.to_vec()))
	}
}

/// No person, so no unload is built and no token checked.
pub struct NoPerson;

#[async_trait::async_trait]
impl PersonhoodSource for NoPerson {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		None
	}
}

/// A person who is alone in ring 3 of People, on a chain of their own.
pub struct LonePerson(MembersChain);

/// The entropy of the key of [`LonePerson`].
const PERSON_ENTROPY: [u8; 32] = [6; 32];

/// The ring that holds [`LonePerson`].
const PERSON_RING: u32 = 3;

impl Default for LonePerson {
	/// The person, once their chain runs.
	fn default() -> Self {
		let collection = PersonhoodCollection::People.ring_collection();
		let member = signer_with_entropy(PERSON_ENTROPY).member_key().expect("a member key");
		let mut entries = ring_in_collection(collection, PERSON_RING, &[member], 1);
		entries.push(included_member_in_collection(collection, member, PERSON_RING));
		let chain = MembersChain::empty();
		chain.store(BEST_BLOCK, entries);
		Self(chain)
	}
}

impl LonePerson {
	/// The alias that the chain lists once the person used `token`.
	pub fn token_alias(&self, token: TokenId) -> [u8; 32] {
		let prover = block_on(self.prover()).expect("the person's keys are fixed");
		token_alias(&prover, token).expect("the person has a key in People")
	}
}

#[async_trait::async_trait]
impl PersonhoodSource for LonePerson {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		let candidate = CollectionCandidate {
			collection: PersonhoodCollection::People,
			entropy: PERSON_ENTROPY,
		};
		let keys = FixedPersonhoodKeys::load(vec![candidate]).await.expect("the keys load");
		Some(PersonhoodProver::new(self.0.prover(), GENESIS, Box::new(keys)))
	}
}

/// The coinage instance that a [`FakeChain`] runs.
const INSTANCE: u32 = 0;

/// The finalized and the best block of a [`FakeChain`] that a test did not move.
const FIRST_BLOCK: u64 = 10;

/// A chain that a test sets the state of. It shows the same state at every
/// block.
#[derive(Default)]
pub struct FakeChain {
	/// The coin at each account.
	pub coins: Mutex<HashMap<[u8; 32], ChainCoin>>,
	/// The exponent that each member key was loaded under, and whether the key is in
	/// a ring.
	pub members: Mutex<HashMap<[u8; 32], (i8, MemberInclusion)>>,
	/// The state of each alias that has one.
	pub aliases: Mutex<HashMap<[u8; 32], AliasState>>,
	/// The unloaded count of each ring, by exponent and ring. A ring that is
	/// not listed reads as one of a runtime that keeps no count.
	pub unloaded: Mutex<HashMap<(i8, u32), u32>>,
	/// The free tokens the chain lists as consumed, by period and alias.
	pub consumed_tokens: Mutex<HashSet<(u32, [u8; 32])>>,
	/// What each account holds of the external asset, zero for the rest.
	pub funds: Mutex<HashMap<[u8; 32], u128>>,
	/// The finalized height, once a test moved it.
	pub finalized: Mutex<Option<u64>>,
	/// The best height, once a test moved it. It is the finalized height
	/// otherwise.
	pub best: Mutex<Option<u64>>,
	/// The free unload tokens of a period, once a test sets them. Both
	/// collections have 20 otherwise.
	pub free_tokens: Mutex<Option<FreeTokenLimits>>,
	/// Whether every read of the state fails. The heads can still be read.
	pub failing: AtomicBool,
}

impl FakeChain {
	fn check(&self) -> Result<(), StorageWatchError> {
		if self.failing.load(Ordering::SeqCst) {
			let failure = RuntimeFailure::host_failure("fake_chain", "the test fails every read");
			return Err(StorageWatchError::Chain(failure));
		}
		Ok(())
	}

	/// The keys that ring `ring` of `collection` includes, in ring order, with the
	/// state of the ring.
	fn ring_members(
		&self,
		collection: RingCollectionId,
		ring: u32,
	) -> Option<(RingState, Vec<RingVrfPublicKey>)> {
		let members = self.members.lock();
		let mut included: Vec<_> = members
			.iter()
			.filter(|(_, (exponent, _))| recycler_collection(INSTANCE, *exponent) == collection)
			.filter_map(|(key, (_, inclusion))| match inclusion {
				MemberInclusion::Included { page, position, ring } => {
					Some(((*page, *position), *ring, *key))
				},
				MemberInclusion::Onboarding | MemberInclusion::Suspended => None,
			})
			.filter(|(_, state, _)| state.ring_index == ring)
			.collect();
		included.sort_by_key(|(position, _, _)| *position);
		let (_, state, _) = *included.first()?;
		Some((state, included.into_iter().map(|(_, _, key)| RingVrfPublicKey(key)).collect()))
	}
}

#[async_trait::async_trait]
impl CoinageChain for FakeChain {
	async fn heads(&self) -> Result<Heads, StorageWatchError> {
		let finalized = self.finalized.lock().unwrap_or(FIRST_BLOCK);
		let best = self.best.lock().unwrap_or(finalized);
		let block = |number| HashAndNumber { hash: H256([1; 32]), number };
		Ok(Heads { finalized: block(finalized), best: block(best) })
	}

	async fn coins_at(
		&self,
		_: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError> {
		self.check()?;
		let coins = self.coins.lock();
		Ok(accounts.iter().map(|account| coins.get(account).copied()).collect())
	}

	async fn members_at(
		&self,
		_: H256,
		keys: &[[u8; 32]],
	) -> Result<Vec<Option<(u32, i8)>>, StorageWatchError> {
		self.check()?;
		let members = self.members.lock();
		let loaded = |key| members.get(key).map(|(exponent, _)| (INSTANCE, *exponent));
		Ok(keys.iter().map(loaded).collect())
	}

	async fn aliases_at(
		&self,
		_: H256,
		_: i8,
		_: u32,
		aliases: &[[u8; 32]],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError> {
		self.check()?;
		let states = self.aliases.lock();
		Ok(aliases.iter().map(|alias| states.get(alias).copied()).collect())
	}

	async fn unloaded_at(
		&self,
		_: H256,
		exponent: i8,
		ring: u32,
	) -> Result<Option<u32>, StorageWatchError> {
		self.check()?;
		Ok(self.unloaded.lock().get(&(exponent, ring)).copied())
	}

	async fn tokens_consumed_at(
		&self,
		_: H256,
		tokens: &[(u32, [u8; 32])],
	) -> Result<Vec<bool>, StorageWatchError> {
		self.check()?;
		let consumed = self.consumed_tokens.lock();
		Ok(tokens.iter().map(|token| consumed.contains(token)).collect())
	}

	async fn free_token_limits_at(
		&self,
		_: HashAndNumber,
	) -> Result<FreeTokenLimits, StorageWatchError> {
		self.check()?;
		Ok(self
			.free_tokens
			.lock()
			.unwrap_or(FreeTokenLimits { people: 20, lite_people: 20 }))
	}

	async fn nonce_at(&self, _: H256, _: [u8; 32]) -> Result<u32, StorageWatchError> {
		self.check()?;
		Ok(0)
	}

	async fn funds_at(&self, _: H256, account: [u8; 32]) -> Result<u128, StorageWatchError> {
		self.check()?;
		Ok(self.funds.lock().get(&account).copied().unwrap_or(0))
	}
}

#[async_trait::async_trait]
impl MembersReader for FakeChain {
	async fn member_inclusions(
		&self,
		_: H256,
		_: H256,
		collection: RingCollectionId,
		keys: &[RingVrfPublicKey],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		self.check()?;
		let members = self.members.lock();
		let inclusion = |key: &RingVrfPublicKey| {
			let (exponent, inclusion) = members.get(&key.0)?;
			(recycler_collection(INSTANCE, *exponent) == collection).then_some(*inclusion)
		};
		Ok(keys.iter().map(inclusion).collect())
	}

	async fn read_ring_snapshot(
		&self,
		_: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		self.check()?;
		let (state, members) = self
			.ring_members(collection, ring_index)
			.ok_or(MembersReadError::RingNotFound { collection, ring_index })?;
		let (revision, exponent) = (state.revision, RingExponent::R2e9);
		Ok(RingSnapshot { collection, ring_index, revision, exponent, members, at })
	}
}
