//! How many requests a round sends to a node, whose storage a test scripts.

use super::{
	token_supply::{PERSON_ENTROPY, Person},
	*,
};
use crate::{
	coinage::chain::{CoinageStorage, recycler_collection},
	runtime::membership::{
		BEST_BLOCK, RingVrfPublicKey, included_member_in_collection, ring_in_collection,
	},
};

/// The observer of a wallet over the storage of a scripted People chain.
struct NodeBench {
	wallet: TestWallet,
	people: MembersChain,
	observer: Observer,
}

impl NodeBench {
	/// A wallet of [`Person`], whom a ring of People holds.
	fn new() -> Self {
		let people = MembersChain::empty();
		let person = signer_with_entropy(PERSON_ENTROPY).member_key().unwrap();
		let collection = PersonhoodCollection::People.ring_collection();
		people.store(BEST_BLOCK, ring_in_collection(collection, 0, &[person], 1));
		people.store(BEST_BLOCK, vec![included_member_in_collection(collection, person, 0)]);
		people.answer_view_functions((20u32, 20u32));
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let runtime = Arc::new(people.runtime());
		let observer = Observer::new(ObserverDeps {
			store: wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			chain: Arc::new(CoinageStorage::new(runtime.clone(), runtime, GENESIS, 0)),
			members: Arc::new(people.storage()),
			people_genesis: GENESIS,
			stack_run: stack_run(),
			personhood: Arc::new(Person),
			engine: unbuilt_engine(wallet.db.clone()),
		});
		Self { wallet, people, observer }
	}

	/// Holds a coin, and an entry in each of the rings `0..rings`, which are of several
	/// denominations. Returns the entries.
	fn hold_assets(&self, rings: u32) -> Vec<Asset> {
		self.wallet.coin(3);
		(0..rings).map(|ring| self.hold_entry_in_ring(ring)).collect()
	}

	fn hold_entry_in_ring(&self, ring: u32) -> Asset {
		let exponent = u8::try_from(ring % 5).unwrap();
		let entry = self.wallet.entry(exponent, 0);
		let member = RingVrfPublicKey(own_keys().member(&entry).unwrap());
		let collection = recycler_collection(0, i8::try_from(exponent).unwrap());
		self.people
			.store(BEST_BLOCK, ring_in_collection(collection, ring, &[member], 1));
		let listed = included_member_in_collection(collection, member, ring);
		self.people.store(BEST_BLOCK, vec![listed]);
		entry
	}

	/// Runs a round and returns how many storage reads it sent.
	fn count_reads_of_round(&self) -> usize {
		let count = || self.people.request_count("state_queryStorageAt");
		let before = count();
		block_on(self.observer.observe(NOW, &chain_params())).unwrap();
		count() - before
	}

	fn observed_ring(&self, entry: &Asset) -> Option<u32> {
		Some(self.wallet.view().entry_in_ring(entry)?.ring)
	}
}

/// Blocks come every two seconds. A wallet of a few hundred rings would fall behind the
/// chain if each ring and each denomination took reads of its own.
#[test]
fn a_round_sends_as_many_requests_for_many_rings_as_for_one() {
	let (one, many) = (NodeBench::new(), NodeBench::new());
	one.hold_assets(1);
	let entries = many.hold_assets(20);

	let reads = [&one, &many].map(NodeBench::count_reads_of_round);

	assert_eq!(reads, [11, 11]);
	let rings: Vec<Option<u32>> = entries.iter().map(|entry| many.observed_ring(entry)).collect();
	assert_eq!(rings, (0..20).map(Some).collect::<Vec<_>>());
	assert_eq!(many.wallet.view().unload_allowance().map(|allowance| allowance.tokens), Some(20));
}
