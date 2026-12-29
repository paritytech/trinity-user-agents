use core::sync::atomic::Ordering;

use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PeerCoin, PrivacyPolicy, PurseId,
		assembly::AssetKeys,
		chain::{AliasState, ChainCoin, RecyclerRing},
		classification::{ExportStatus, export_status},
		ledger::{
			self, AssetKind, CoinOnChain, Disclosure, EntryOnChain, EntryRead, Observation,
			Observed, commit_marks, mark_disclosed,
		},
		operation::{OpKey, Retry},
		record_params::{Call, RecordParams},
		registration::{Admission, RecordAssets},
		testing::{
			FakeChain, FixedSeed, NOW, TestWallet, allocate_asset, chain_params, entry_in_ring,
			peer_coin, people_chain, present_coin, register_records, set_status, stack_run,
			unbuilt_engine,
		},
	},
	durable::DurableTxId,
	runtime::membership::{GENESIS, MemberInclusion, MembersChain, RingState},
};

mod changed_values;
mod final_claims;
mod node_requests;

/// A wallet, its chain and the observer over both.
pub struct Bench {
	/// The wallet.
	pub wallet: TestWallet,
	/// Its chain.
	pub chain: Arc<FakeChain>,
	observer: Observer,
}

impl Bench {
	/// An empty wallet of the fastest policy.
	pub fn new() -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let chain: Arc<FakeChain> = Arc::default();
		let observer = Observer::new(ObserverDeps {
			store: wallet.db.clone(),
			keys: CachedAssetKeys::new(Arc::new(FixedSeed)),
			people: people_chain(&chain),
			stack_run: stack_run(),
			engine: unbuilt_engine(wallet.db.clone()),
		});
		Self { wallet, chain, observer }
	}

	fn observe(&self) {
		block_on(self.observer.observe(NOW, &chain_params())).unwrap();
	}

	fn coin_observation(&self, coin: Asset) -> Observation<CoinRead> {
		*self.wallet.view().coin_observation(&coin).expect("the coin was read")
	}

	fn observed_entry(&self, entry: Asset) -> EntryRead {
		let view = self.wallet.view();
		view.entry_observation(&entry).expect("the entry was read").observation.value
	}

	/// Puts a coin of `exponent` at `account` in the best block.
	fn put_coin(&self, account: [u8; 32], exponent: i8) {
		let coin = ChainCoin { instance: 0, value: exponent, age: 0, locked_until: None };
		self.chain.best_state.coins.lock().insert(account, coin);
	}

	/// Lists the key of `entry`, which has the exponent `exponent`, first in `ring`.
	fn put_entry(&self, entry: &Asset, exponent: i8, ring: RingState) {
		let inclusion = MemberInclusion::Included { page: 0, position: 0, ring };
		let member = own_keys().member(entry).unwrap();
		self.chain.best_state.members.lock().insert(member, (exponent, inclusion));
	}

	/// A coin of exponent 2 that no block has shown.
	fn fresh_coin(&self) -> Asset {
		allocate_asset(&self.wallet.db, AssetKind::Coin, 2)
	}

	/// Registers one transaction as the operation `id`.
	pub fn register(&self, id: u8, inputs: &[Asset], outputs: &[Asset]) -> DurableTxId {
		let engine = unbuilt_engine(self.wallet.db.clone());
		let assets = RecordAssets { inputs: inputs.to_vec(), outputs: outputs.to_vec() };
		let was_handed_out = |input: &Asset| self.wallet.view().disclosure(input).is_some();
		let admission = if inputs.iter().any(was_handed_out) {
			Admission::Reclaim
		} else {
			Admission::Ordinary
		};
		let params = RecordParams::unbuilt(Call::Transfer, Retry::Until(NOW + 600)).to_params();
		let operation = OpKey::own([id; 32]);
		register_records(&engine, &operation, admission, vec![(assets, params)]).unwrap()[0]
	}

	/// A waiting claim of a peer's coin, registered before a block has shown the coin.
	pub fn claim(&self, id: u8) -> (DurableTxId, PeerCoin, Asset) {
		let (coin, output) = (peer_coin(id), self.fresh_coin());
		let claim = self.register(id, &[Asset::PeerCoin(coin.account())], &[output]);
		(claim, coin, output)
	}
}

fn own_keys() -> AssetKeys {
	block_on(AssetKeys::load(&FixedSeed)).unwrap()
}

#[test]
fn a_coin_is_observed_at_the_best_block_with_its_exponent_age_and_lock() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(3);
	let account = own_keys().coin_account(&coin).unwrap();
	let on_chain = ChainCoin { instance: 0, value: 3, age: 2, locked_until: Some(NOW + 5) };
	bench.chain.best_state.coins.lock().insert(account, on_chain);
	bench.chain.split_finalized_state();

	bench.observe();

	let observation = bench.coin_observation(coin);
	assert_eq!(observation.observed, Observed::UpToDate);
	let expected =
		CoinOnChain { exponent: Exponent::new(3).unwrap(), age: 2, locked_until: Some(NOW + 5) };
	assert_eq!(observation.value, CoinRead::Present(expected));
}

/// The claim of such a coin ends at once instead of waiting for a coin that never
/// becomes one of this layer's.
#[test]
fn a_coin_of_another_instance_is_recorded_as_one() {
	let bench = Bench::new();
	let (_, coin, _) = bench.claim(1);
	let foreign = ChainCoin { instance: 7, value: 3, age: 0, locked_until: None };
	bench.chain.best_state.coins.lock().insert(coin.account(), foreign);

	bench.observe();

	let observation = bench.coin_observation(Asset::PeerCoin(coin.account()));
	assert_eq!(observation.value, CoinRead::OtherInstance);
}

#[test]
fn a_failed_read_never_reaches_the_ledger_as_absent() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(3);
	bench.chain.failing.store(true, Ordering::SeqCst);
	bench.observe();
	let observation = bench.coin_observation(coin);
	assert_eq!(observation.observed, Observed::Stale);
	assert_eq!(observation.value, present_coin(3, 0, None), "the last stored value stands");
}

/// The connection drops before the last read of a round. Stored as unknown, the count
/// would keep an entry from ever becoming ready by time, and a payment would count it
/// as missing.
#[test]
fn a_failed_read_of_the_unloaded_counts_keeps_the_stored_count() {
	let bench = Bench::new();
	let entry = bench.wallet.add_entry(4, 0);
	let EntryOnChain { revision, members, included, .. } = entry_in_ring(3);
	let ring = RingState { ring_index: 3, revision, members, included, immutable_since: None };
	bench.put_entry(&entry, 4, ring);
	bench.chain.best_state.unloaded.lock().insert((4, 3), 17);
	bench.observe();
	bench.chain.failing_unloaded_counts.store(true, Ordering::SeqCst);

	bench.observe();

	let counted = EntryOnChain { unloaded: Some(17), ..entry_in_ring(3) };
	assert_eq!(bench.observed_entry(entry), EntryRead::Included(counted));
}

#[test]
fn an_entry_is_observed_in_its_ring_with_its_expiry_and_the_unloaded_count() {
	let bench = Bench::new();
	let entry = bench.wallet.add_entry(4, 0);
	let member = own_keys().member(&entry).unwrap();
	let ring = RingState {
		ring_index: 3,
		revision: 9,
		members: 300,
		included: 290,
		immutable_since: Some(NOW),
	};
	let inclusion = MemberInclusion::Included { page: 1, position: 2, ring };
	bench.chain.best_state.members.lock().insert(member, (4, inclusion));
	bench.chain.best_state.unloaded.lock().insert((4, 3), 17);

	bench.observe();

	let expected = EntryOnChain {
		ring: 3,
		revision: 9,
		page: 1,
		position: 2,
		members: 300,
		included: 290,
		closed: true,
		expires_at: Some(NOW + 90 * 24 * 3600),
		locked_until: None,
		unloaded: Some(17),
	};
	assert_eq!(bench.observed_entry(entry), EntryRead::Included(expected));
}

/// Another device unloaded the entry. It must not count here any more, and the
/// coins of its unload still get their quality from its ring.
#[test]
fn an_unloaded_entry_keeps_its_position_in_the_ring() {
	let bench = Bench::new();
	let entry = bench.wallet.add_entry(4, 0);
	let EntryOnChain { revision, members, included, .. } = entry_in_ring(0);
	let ring = RingState { ring_index: 0, revision, members, included, immutable_since: None };
	let inclusion = MemberInclusion::Included { page: 0, position: 0, ring };
	let state = &bench.chain.best_state;
	state.members.lock().insert(own_keys().member(&entry).unwrap(), (4, inclusion));
	let ring = RecyclerRing { exponent: Exponent::new(4).unwrap(), index: 0 };
	let alias = own_keys().alias(&entry).unwrap();
	state.aliases.lock().insert((ring, alias), AliasState::Unloaded);

	bench.observe();

	assert_eq!(bench.observed_entry(entry), EntryRead::Unloaded(entry_in_ring(0)));
}

/// The node still syncs, so nothing it shows is stored, and nothing may be concluded
/// from it.
#[test]
fn a_block_below_the_finalized_one_changes_nothing() {
	let bench = Bench::new();
	let (_, coin, _) = bench.claim(1);
	*bench.chain.finalized.lock() = Some(50);
	bench.observe();
	bench.put_coin(coin.account(), 5);
	*bench.chain.finalized.lock() = Some(40);

	bench.observe();

	let observation = bench.coin_observation(Asset::PeerCoin(coin.account()));
	assert_eq!(observation.value, CoinRead::Absent);
	assert_eq!(observation.observed, Observed::Stale);
}

/// The ledger never deletes an asset, so without this every block would read each
/// coin the wallet ever held.
#[test]
fn an_asset_that_no_block_can_change_is_not_read_again() {
	let bench = Bench::new();
	let [open, spent, claimed] = [(); 3].map(|()| bench.wallet.add_coin(3));
	let spend = bench.register(1, &[spent], &[]);
	set_status(&bench.wallet.db, spend, "FINALIZED_SUCCESS", None);
	let never_minted = bench.fresh_coin();
	let mint = bench.register(2, &[], &[never_minted]);
	set_status(&bench.wallet.db, mint, "FAILURE", Some("EXPIRED"));
	bench.hand_out(claimed);
	block_on(
		bench
			.wallet
			.db
			.write(move |tx| ledger::record_final_claims(tx, &[claimed], NOW)),
	)
	.unwrap();
	let (ended, _, _) = bench.claim(3);
	set_status(&bench.wallet.db, ended, "FAILURE", Some("EXPIRED"));
	let (_, waiting_coin, waiting_output) = bench.claim(4);

	let mut observed = find_changeable_assets(&bench.wallet.view()).coins;

	observed.sort();
	let mut expected = vec![open, waiting_output, Asset::PeerCoin(waiting_coin.account())];
	expected.sort();
	assert_eq!(observed, expected);
}

/// The claim of a coin that nobody had seen gets its value when it is built. Until then its
/// output cannot be on chain, so no round reads it and no round stores a value for it.
#[test]
fn the_output_of_a_claim_without_a_value_is_not_read() {
	let bench = Bench::new();
	let allocate = |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Coin, &[None])
	};
	let output = block_on(bench.wallet.db.write(allocate)).unwrap()[0];
	let coin = peer_coin(1);
	bench.register(1, &[Asset::PeerCoin(coin.account())], &[output]);
	bench.put_coin(coin.account(), 5);

	bench.observe();

	let view = bench.wallet.view();
	assert_eq!(view.coin_observation(&output), None);
	assert_eq!(view.asset(&output), None);
	assert!(view.coin_on_chain(&Asset::PeerCoin(coin.account())).is_some());
}
