//! Stands in for what the plug-ins get from the rest of the core: the seed, the
//! person and the People chain.

use core::sync::atomic::{AtomicBool, Ordering};
use std::{
	collections::{HashMap, HashSet},
	sync::OnceLock,
};

use futures::{channel::oneshot, executor::block_on};
use parking_lot::Mutex;
use subxt::utils::H256;
use zeroize::Zeroizing;

use crate::{
	chain::{HashAndNumber, Heads, StorageWatchError},
	chain_runtime::RuntimeFailure,
	coinage::{
		assembly::token_alias,
		chain::{
			AliasState, ChainCoin, CoinageChain, FreeTokenLimits, RecyclerRing, recycler_collection,
		},
		ledger::TokenId,
		plugins::{PersonhoodSource, Seed},
		testing::NOW,
	},
	runtime::{
		membership::{
			BEST_BLOCK, CollectionMember, GENESIS, MemberInclusion, MembersChain, MembersReadError,
			MembersReader, RingCollectionId, RingExponent, RingSnapshot, RingState,
			RingVrfPublicKey, RingVrfSigner, included_member_in_collection, ring_in_collection,
			signer_with_entropy,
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

impl LonePerson {
	/// The person before any ring holds them.
	pub fn in_no_ring() -> Self {
		Self(MembersChain::empty())
	}
}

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

/// The finalized block of a [`FakeChain`] that a test did not move.
const FIRST_FINALIZED: u64 = 10;

/// How far the best block of a [`FakeChain`] is ahead of the finalized one, until a
/// test moves it.
const FINALITY_LAG: u64 = 2;

/// The hash of the finalized block of a [`FakeChain`], at every height.
pub const FINALIZED_HASH: H256 = H256([1; 32]);

/// The hash of the best block of a [`FakeChain`], at every height.
pub const BEST_HASH: H256 = H256([2; 32]);

/// A chain with a finalized and a best block, whose state a test sets.
#[derive(Default)]
pub struct FakeChain {
	/// What the best block shows, and the finalized one too unless it has a state of
	/// its own.
	pub best_state: FakeState,
	finalized_state: OnceLock<FakeState>,
	/// The finalized height, once a test moved it.
	pub finalized: Mutex<Option<u64>>,
	/// The best height, once a test moved it.
	pub best: Mutex<Option<u64>>,
	/// The time of both blocks in Unix seconds, once a test moved it. It is [`NOW`]
	/// otherwise.
	pub time: Mutex<Option<u64>>,
	/// The free unload tokens of a period, once a test sets them. Both
	/// collections have 20 otherwise.
	pub free_tokens: Mutex<Option<FreeTokenLimits>>,
	/// When set, the next read of coins takes it, and answers with what the block shows
	/// now only once it fires.
	pub next_coin_read_gate: Mutex<Option<oneshot::Receiver<()>>>,
	/// Whether every read of the state fails. The heads and their time can still be
	/// read.
	pub failing: AtomicBool,
	/// The account whose coin cannot be read. A read of several coins fails when it is
	/// among them.
	pub failing_account: Mutex<Option<[u8; 32]>>,
	/// Whether no key can be looked up in the rings.
	pub failing_inclusions: AtomicBool,
	/// Whether the unloaded counts of rings cannot be read.
	pub failing_unloaded_counts: AtomicBool,
	/// When set, the next read of an account's funds takes it, and answers only once it
	/// fires.
	pub next_funds_read_gate: Mutex<Option<oneshot::Receiver<()>>>,
}

/// What a block of a [`FakeChain`] shows.
#[derive(Default)]
pub struct FakeState {
	/// The coin at each account.
	pub coins: Mutex<HashMap<[u8; 32], ChainCoin>>,
	/// The exponent that each member key was loaded under, and whether the key is in
	/// a ring.
	pub members: Mutex<HashMap<[u8; 32], (i8, MemberInclusion)>>,
	/// The keys that personhood collections hold, and whether each is in a ring.
	pub persons: Mutex<Vec<(PersonhoodCollection, RingVrfPublicKey, MemberInclusion)>>,
	/// The state of each alias that has one.
	pub aliases: Mutex<HashMap<[u8; 32], AliasState>>,
	/// The unloaded count of each ring, by exponent and ring. A ring that is
	/// not listed reads as one of a runtime that keeps no count.
	pub unloaded: Mutex<HashMap<(i8, u32), u32>>,
	/// The free tokens the chain lists as consumed, by period and alias.
	pub consumed_tokens: Mutex<HashSet<(u32, [u8; 32])>>,
	/// What each account holds of the external asset, zero for the rest.
	pub funds: Mutex<HashMap<[u8; 32], u128>>,
	/// The next nonce of each account, zero for the rest.
	pub nonces: Mutex<HashMap<[u8; 32], u32>>,
}

impl FakeChain {
	/// The state of the finalized block, which is empty at first and separate from
	/// the one of the best block from now on.
	pub fn split_finalized_state(&self) -> &FakeState {
		self.finalized_state.get_or_init(FakeState::default)
	}

	/// The state of the block `at`, or an error while the reads fail.
	fn state_at(&self, at: H256) -> Result<&FakeState, StorageWatchError> {
		self.check()?;
		if at == BEST_HASH {
			return Ok(&self.best_state);
		}
		assert_eq!(at, FINALIZED_HASH, "a read at a block that is neither head");
		Ok(self.finalized_state.get().unwrap_or(&self.best_state))
	}

	fn check(&self) -> Result<(), StorageWatchError> {
		fail_if(self.failing.load(Ordering::SeqCst))
	}
}

/// An error when the test wants the read to fail.
fn fail_if(is_failing: bool) -> Result<(), StorageWatchError> {
	if is_failing {
		let failure = RuntimeFailure::host_failure("fake_chain", "the test fails this read");
		return Err(StorageWatchError::Chain(failure));
	}
	Ok(())
}

impl FakeState {
	/// Whether and where `key` is in a ring of `collection`.
	fn inclusion(
		&self,
		collection: RingCollectionId,
		key: RingVrfPublicKey,
	) -> Option<MemberInclusion> {
		let members = self.members.lock();
		let entry = members
			.get(&key.0)
			.filter(|(exponent, _)| recycler_collection(INSTANCE, *exponent) == collection)
			.map(|(_, inclusion)| *inclusion);
		let persons = self.persons.lock();
		let person = persons
			.iter()
			.find(|(held_in, held, _)| held_in.ring_collection() == collection && *held == key)
			.map(|(_, _, inclusion)| *inclusion);
		entry.or(person)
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
		let finalized = self.finalized.lock().unwrap_or(FIRST_FINALIZED);
		let best = self.best.lock().unwrap_or(finalized + FINALITY_LAG);
		Ok(Heads {
			finalized: HashAndNumber { hash: FINALIZED_HASH, number: finalized },
			best: HashAndNumber { hash: BEST_HASH, number: best },
		})
	}

	async fn time_at(&self, _: H256) -> Result<u64, StorageWatchError> {
		Ok(self.time.lock().unwrap_or(NOW))
	}

	async fn coins_at(
		&self,
		at: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError> {
		let failing = *self.failing_account.lock();
		fail_if(failing.is_some_and(|account| accounts.contains(&account)))?;
		let shown = {
			let coins = self.state_at(at)?.coins.lock();
			accounts.iter().map(|account| coins.get(account).copied()).collect()
		};
		let gate = self.next_coin_read_gate.lock().take();
		if let Some(gate) = gate {
			gate.await.expect("the test opens the gate");
		}
		Ok(shown)
	}

	async fn members_at(
		&self,
		at: H256,
		keys: &[[u8; 32]],
	) -> Result<Vec<Option<(u32, i8)>>, StorageWatchError> {
		let members = self.state_at(at)?.members.lock();
		let loaded = |key| members.get(key).map(|(exponent, _)| (INSTANCE, *exponent));
		Ok(keys.iter().map(loaded).collect())
	}

	async fn aliases_at(
		&self,
		at: H256,
		aliases: &[(RecyclerRing, [u8; 32])],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError> {
		let states = self.state_at(at)?.aliases.lock();
		Ok(aliases.iter().map(|(_, alias)| states.get(alias).copied()).collect())
	}

	async fn unloaded_at(
		&self,
		at: H256,
		rings: &[RecyclerRing],
	) -> Result<Vec<Option<u32>>, StorageWatchError> {
		fail_if(self.failing_unloaded_counts.load(Ordering::SeqCst))?;
		let counts = self.state_at(at)?.unloaded.lock();
		Ok(rings
			.iter()
			.map(|ring| counts.get(&(ring.exponent, ring.index)).copied())
			.collect())
	}

	async fn tokens_consumed_at(
		&self,
		at: H256,
		tokens: &[(u32, [u8; 32])],
	) -> Result<Vec<bool>, StorageWatchError> {
		let consumed = self.state_at(at)?.consumed_tokens.lock();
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

	async fn nonce_at(&self, at: H256, account: [u8; 32]) -> Result<u32, StorageWatchError> {
		Ok(self.state_at(at)?.nonces.lock().get(&account).copied().unwrap_or(0))
	}

	async fn funds_at(&self, at: H256, account: [u8; 32]) -> Result<u128, StorageWatchError> {
		let shown = self.state_at(at)?.funds.lock().get(&account).copied().unwrap_or(0);
		let gate = self.next_funds_read_gate.lock().take();
		if let Some(gate) = gate {
			gate.await.expect("the test opens the gate");
		}
		Ok(shown)
	}
}

#[async_trait::async_trait]
impl MembersReader for FakeChain {
	async fn member_inclusions(
		&self,
		_: H256,
		at: H256,
		members: &[CollectionMember],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		fail_if(self.failing_inclusions.load(Ordering::SeqCst))?;
		let state = self.state_at(at)?;
		Ok(members
			.iter()
			.map(|member| state.inclusion(member.collection, member.key))
			.collect())
	}

	async fn read_ring_snapshot(
		&self,
		_: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		let (state, members) = self
			.state_at(at)?
			.ring_members(collection, ring_index)
			.ok_or(MembersReadError::RingNotFound { collection, ring_index })?;
		let (revision, exponent) = (state.revision, RingExponent::R2e9);
		Ok(RingSnapshot { collection, ring_index, revision, exponent, members, at })
	}
}
