//! Stands in for what the plug-ins get from the rest of the core: the seed, the
//! person and the People chain.

use core::sync::atomic::{AtomicBool, Ordering};
use std::{
	collections::{HashMap, HashSet},
	sync::{Arc, OnceLock},
};

use futures::{channel::oneshot, executor::block_on, future::pending};
use parking_lot::Mutex;
use subxt::utils::H256;
use tokio::task::yield_now;
use zeroize::Zeroizing;

use crate::{
	chain::{HashAndNumber, Heads, StorageWatchError},
	chain_runtime::RuntimeFailure,
	coinage::{
		assembly::Seed,
		chain::{
			AliasState, ChainCoin, CoinageChain, CoinageChainReader, FreeTokenLimits, LoadedEntry,
			RecyclerRing, recycler_collection,
		},
		testing::{NOW, chain_params},
		tokens::{PersonhoodSource, TokenId},
	},
	runtime::{
		membership::{
			CollectionMember, GENESIS, MemberInclusion, MembersChain, MembersReadError,
			MembersReader, MembershipProver, RingCollectionId, RingExponent, RingSnapshot,
			RingState, RingVrfPublicKey, RingVrfSigner, signer_with_entropy,
		},
		personhood::{
			CollectionCandidate, FixedPersonhoodKeys, PersonhoodCollection, PersonhoodProver,
			PersonhoodRing,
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

/// A person whose keys are unavailable, as before the user signs in.
pub struct NoPerson;

#[async_trait::async_trait]
impl PersonhoodSource for NoPerson {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		None
	}
}

/// A person who is alone in ring 3 of People.
pub struct LonePerson {
	/// The chain that has the ring.
	chain: Arc<FakeChain>,
}

/// The entropy of the key of [`LonePerson`].
const PERSON_ENTROPY: [u8; 32] = [6; 32];

/// The ring that holds [`LonePerson`].
pub const PERSON_RING: PersonhoodRing =
	PersonhoodRing { collection: PersonhoodCollection::People, index: 3 };

impl LonePerson {
	/// The person, whom this puts into their ring on `chain`. The root of the ring includes them.
	pub fn join(chain: &Arc<FakeChain>) -> Self {
		chain.set_person(MemberInclusion::Included { page: 0, position: 0, ring: person_ring(1) });
		Self { chain: chain.clone() }
	}

	/// The alias that the chain lists once the person used `token`.
	pub fn token_alias(&self, token: TokenId) -> [u8; 32] {
		let prover = block_on(self.prover()).expect("the person's keys are fixed");
		token.alias(&prover).expect("the person has a key in People")
	}
}

fn person_key() -> RingVrfPublicKey {
	signer_with_entropy(PERSON_ENTROPY).member_key().expect("a member key")
}

/// The ring of the person, whose root includes `included` keys.
pub fn person_ring(included: u32) -> RingState {
	let ring_index = PERSON_RING.index;
	RingState { ring_index, revision: 1, members: 1, included, immutable_since: None }
}

#[async_trait::async_trait]
impl PersonhoodSource for LonePerson {
	async fn prover(&self) -> Option<PersonhoodProver<'static>> {
		let candidate = CollectionCandidate {
			collection: PersonhoodCollection::People,
			entropy: PERSON_ENTROPY,
		};
		let keys = FixedPersonhoodKeys::load(vec![candidate]).await.expect("the keys load");
		// The layer names the block of every read, so nobody asks for the heads.
		let unused_heads = Arc::new(MembersChain::empty().runtime());
		let rings = MembershipProver::new(self.chain.clone(), unused_heads);
		Some(PersonhoodProver::new(rings, GENESIS, Box::new(keys)))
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

/// A chain with a finalized and a best block, whose state a test sets. Each read is answered
/// only when it is polled again, so a test can count the reads that wait for each other.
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
	/// Whether every read of the state fails. The heads and their time can still be
	/// read.
	pub failing: AtomicBool,
	/// The account whose coin cannot be read. A read of several coins fails when it is among
	/// them.
	pub failing_account: Mutex<Option<[u8; 32]>>,
	/// Whether the states of aliases cannot be read.
	pub failing_aliases: AtomicBool,
	/// Whether the unloaded counts of rings cannot be read.
	pub failing_unloaded_counts: AtomicBool,
	/// Whether the keys of rings cannot be read. Where a key is in a ring can still be read.
	pub failing_ring_keys: AtomicBool,
	/// Whether the free tokens of a period are never answered.
	pub silent_free_tokens: AtomicBool,
	/// When set, the next read of coins takes it, and answers only once it fires, with what
	/// the block shows now.
	pub next_coin_read_gate: Mutex<Option<oneshot::Receiver<()>>>,
	/// When set, the next read of an account's funds takes it, and answers only once it
	/// fires, with what the block shows now.
	pub next_funds_read_gate: Mutex<Option<oneshot::Receiver<()>>>,
	/// Whether the keys of rings are never answered.
	pub silent_ring_keys: AtomicBool,
	/// Whether there is a new best block each time that the heads are read.
	pub grows_with_each_look: AtomicBool,
	/// The number of the block of each read of the free tokens, in order.
	pub free_token_reads: Mutex<Vec<u64>>,
}

/// What a block of a [`FakeChain`] shows.
#[derive(Default)]
pub struct FakeState {
	/// The coin at each account.
	pub coins: Mutex<HashMap<[u8; 32], ChainCoin>>,
	/// The exponent that each member key was loaded under, and whether the key is in
	/// a ring.
	pub members: Mutex<HashMap<[u8; 32], (i8, MemberInclusion)>>,
	/// The keys of `members` that were loaded into another coinage instance.
	pub members_of_other_instance: Mutex<HashSet<[u8; 32]>>,
	/// The key of [`LonePerson`] and where it is in a ring of People, once a test puts it
	/// there.
	pub person: Mutex<Option<(RingVrfPublicKey, MemberInclusion)>>,
	/// The state of each alias that has one, by its ring.
	pub aliases: Mutex<HashMap<(RecyclerRing, [u8; 32]), AliasState>>,
	/// The unloaded count of each ring, by exponent and ring. A ring that is
	/// not listed makes the chain one whose runtime keeps no counts.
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

	/// Sets where the key of [`LonePerson`] is in a ring of People at the best block.
	pub fn set_person(&self, inclusion: MemberInclusion) {
		*self.best_state.person.lock() = Some((person_key(), inclusion));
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
		fail_if(&self.failing)
	}
}

/// An error when the test has set `failing`.
fn fail_if(failing: &AtomicBool) -> Result<(), StorageWatchError> {
	if failing.load(Ordering::SeqCst) { Err(failed_read()) } else { Ok(()) }
}

fn failed_read() -> StorageWatchError {
	let failure = RuntimeFailure::host_failure("fake_chain", "the test fails this read");
	StorageWatchError::Chain(failure)
}

/// Waits until the test opens `gate`, if it has set one.
async fn pass_gate(gate: &Mutex<Option<oneshot::Receiver<()>>>) {
	let gate = gate.lock().take();
	if let Some(gate) = gate {
		gate.await.expect("the test opens the gate");
	}
}

impl FakeState {
	/// Whether and where `key` is in a ring of `collection`.
	fn inclusion(
		&self,
		collection: RingCollectionId,
		key: &RingVrfPublicKey,
	) -> Option<MemberInclusion> {
		if collection == PersonhoodCollection::People.ring_collection() {
			let (person, inclusion) = (*self.person.lock())?;
			return (*key == person).then_some(inclusion);
		}
		let members = self.members.lock();
		let (exponent, inclusion) = members.get(&key.0)?;
		(recycler_collection(INSTANCE, *exponent) == collection).then_some(*inclusion)
	}

	/// The keys that ring `ring` of `collection` includes, in ring order, with the
	/// state of the ring.
	fn ring_members(
		&self,
		collection: RingCollectionId,
		ring: u32,
	) -> Option<(RingState, Vec<RingVrfPublicKey>)> {
		if collection == PERSON_RING.collection.ring_collection() {
			let (person, inclusion) = (*self.person.lock())?;
			let MemberInclusion::Included { ring: state, .. } = inclusion else { return None };
			return (state.ring_index == ring).then(|| (state, vec![person]));
		}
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
		yield_now().await;
		let finalized = self.finalized.lock().unwrap_or(FIRST_FINALIZED);
		let best = self.best.lock().unwrap_or(finalized + FINALITY_LAG);
		if self.grows_with_each_look.load(Ordering::SeqCst) {
			*self.best.lock() = Some(best + 1);
		}
		Ok(Heads {
			finalized: HashAndNumber { hash: FINALIZED_HASH, number: finalized },
			best: HashAndNumber { hash: BEST_HASH, number: best },
		})
	}

	async fn time_at(&self, _: H256) -> Result<u64, StorageWatchError> {
		yield_now().await;
		Ok(self.time.lock().unwrap_or(NOW))
	}

	async fn coins_at(
		&self,
		at: H256,
		accounts: &[[u8; 32]],
	) -> Result<Vec<Option<ChainCoin>>, StorageWatchError> {
		yield_now().await;
		let failing = *self.failing_account.lock();
		if failing.is_some_and(|account| accounts.contains(&account)) {
			return Err(failed_read());
		}
		let shown = {
			let coins = self.state_at(at)?.coins.lock();
			accounts.iter().map(|account| coins.get(account).copied()).collect()
		};
		pass_gate(&self.next_coin_read_gate).await;
		Ok(shown)
	}

	async fn members_at(
		&self,
		at: H256,
		keys: &[[u8; 32]],
	) -> Result<Vec<Option<LoadedEntry>>, StorageWatchError> {
		yield_now().await;
		let state = self.state_at(at)?;
		let (members, foreign) = (state.members.lock(), state.members_of_other_instance.lock());
		let loaded = |key: &[u8; 32]| {
			let (exponent, _) = *members.get(key)?;
			let instance = if foreign.contains(key) { INSTANCE + 1 } else { INSTANCE };
			Some(LoadedEntry { instance, exponent })
		};
		Ok(keys.iter().map(loaded).collect())
	}

	async fn aliases_at(
		&self,
		at: H256,
		aliases: &[(RecyclerRing, [u8; 32])],
	) -> Result<Vec<Option<AliasState>>, StorageWatchError> {
		yield_now().await;
		fail_if(&self.failing_aliases)?;
		let states = self.state_at(at)?.aliases.lock();
		Ok(aliases.iter().map(|alias| states.get(alias).copied()).collect())
	}

	async fn unloaded_at(
		&self,
		at: H256,
		rings: &[RecyclerRing],
	) -> Result<Option<Vec<u32>>, StorageWatchError> {
		yield_now().await;
		fail_if(&self.failing_unloaded_counts)?;
		let counts = self.state_at(at)?.unloaded.lock();
		let count =
			|ring: &RecyclerRing| counts.get(&(ring.exponent.to_chain(), ring.index)).copied();
		Ok(rings.iter().map(count).collect())
	}

	async fn tokens_consumed_at(
		&self,
		at: H256,
		tokens: &[(u32, [u8; 32])],
	) -> Result<Vec<bool>, StorageWatchError> {
		yield_now().await;
		let consumed = self.state_at(at)?.consumed_tokens.lock();
		Ok(tokens.iter().map(|token| consumed.contains(token)).collect())
	}

	async fn free_token_limits_at(
		&self,
		at: HashAndNumber,
	) -> Result<FreeTokenLimits, StorageWatchError> {
		self.free_token_reads.lock().push(at.number);
		yield_now().await;
		self.check()?;
		if self.silent_free_tokens.load(Ordering::SeqCst) {
			pending::<()>().await;
		}
		Ok(self
			.free_tokens
			.lock()
			.unwrap_or(FreeTokenLimits { people: 20, lite_people: 20 }))
	}

	async fn nonce_at(&self, at: H256, account: [u8; 32]) -> Result<u32, StorageWatchError> {
		yield_now().await;
		Ok(self.state_at(at)?.nonces.lock().get(&account).copied().unwrap_or(0))
	}

	async fn funds_at(&self, at: H256, account: [u8; 32]) -> Result<u128, StorageWatchError> {
		yield_now().await;
		let shown = self.state_at(at)?.funds.lock().get(&account).copied().unwrap_or(0);
		pass_gate(&self.next_funds_read_gate).await;
		Ok(shown)
	}
}

#[async_trait::async_trait]
impl MembersReader for FakeChain {
	async fn members_pallet_index(&self, _: H256) -> Result<u8, MembersReadError> {
		unimplemented!("the layer names no ring location")
	}

	async fn page_size(&self, _: H256) -> Result<u32, MembersReadError> {
		Ok(chain_params().config().ring_page_size)
	}

	async fn member_ring_index(
		&self,
		_: H256,
		_: H256,
		_: RingCollectionId,
		_: RingVrfPublicKey,
	) -> Result<Option<u32>, MembersReadError> {
		unimplemented!("the layer asks for the ring together with its state")
	}

	async fn member_inclusions(
		&self,
		_: H256,
		at: H256,
		members: &[CollectionMember],
	) -> Result<Vec<Option<MemberInclusion>>, StorageWatchError> {
		yield_now().await;
		let state = self.state_at(at)?;
		let inclusion = |member: &CollectionMember| state.inclusion(member.collection, &member.key);
		Ok(members.iter().map(inclusion).collect())
	}

	async fn read_ring_snapshot(
		&self,
		_: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		yield_now().await;
		fail_if(&self.failing_ring_keys)?;
		if self.silent_ring_keys.load(Ordering::SeqCst) {
			pending::<()>().await;
		}
		let (state, members) = self
			.state_at(at)?
			.ring_members(collection, ring_index)
			.ok_or(MembersReadError::RingNotFound { collection, ring_index })?;
		let (revision, exponent) = (state.revision, RingExponent::R2e9);
		Ok(RingSnapshot { collection, ring_index, revision, exponent, members, at })
	}
}

/// A reader of the People chain that `chain` answers for.
pub fn chain_reader(chain: &Arc<FakeChain>) -> CoinageChainReader {
	CoinageChainReader {
		coinage: chain.clone(),
		members: chain.clone(),
		genesis: H256([0xab; 32]),
		instance: INSTANCE,
	}
}
