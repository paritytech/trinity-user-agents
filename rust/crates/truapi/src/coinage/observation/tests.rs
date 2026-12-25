use core::{pin::pin, sync::atomic::Ordering};

use futures::{channel::oneshot, executor::block_on, poll};

use super::*;
use crate::{
	coinage::{
		Exponent, PeerCoin, PrivacyPolicy, PurseId,
		chain::{AliasState, ChainCoin, FreeTokenLimits},
		classification::{ExportStatus, classify},
		ledger::{
			self, AssetKind, BlockRef, CoinOnChain, EntryOnChain, EntryRead, Mark, Observation,
			Observed, commit_marks, mark_disclosed,
		},
		operation::{OpKey, Retry},
		record_params::{Call, RecordParams},
		registration::{Admission, RecordAssets},
		testing::{
			BEST_HASH, FakeChain, FixedSeed, NOW, NoPerson, TestWallet, chain_params, coin_read,
			entry_in_ring, entry_read, peer_coin, register_records, set_status, stack_run,
			unbuilt_engine,
		},
	},
	durable::DurableTxId,
	runtime::{
		membership::{
			GENESIS, MemberInclusion, MembersChain, RingState, RingVrfSigner, signer_with_entropy,
		},
		personhood::{
			CollectionCandidate, FixedPersonhoodKeys, PersonhoodCollection, PersonhoodProver,
		},
	},
};

mod final_claims;
mod node_requests;
mod token_supply;

/// A wallet, its chain and the observer over both.
struct Bench {
	wallet: TestWallet,
	chain: Arc<FakeChain>,
	observer: Observer,
}

impl Bench {
	fn new() -> Self {
		Self::with_person(Arc::new(NoPerson))
	}

	fn with_person(personhood: Arc<dyn PersonhoodSource>) -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let chain: Arc<FakeChain> = Arc::default();
		let observer = Observer::new(ObserverDeps {
			store: wallet.db.clone(),
			seed: Arc::new(FixedSeed),
			chain: chain.clone(),
			members: chain.clone(),
			people_genesis: GENESIS,
			stack_run: stack_run(),
			personhood,
			engine: unbuilt_engine(wallet.db.clone()),
		});
		Self { wallet, chain, observer }
	}

	fn observe(&self) {
		block_on(self.observer.observe(NOW, &chain_params())).unwrap();
	}

	fn observation(&self, asset: Asset) -> Observation {
		self.wallet.view().observation(&Subject::Asset(asset)).cloned().unwrap()
	}

	/// Puts a coin of `exponent` at `account` in the best block.
	fn put_coin(&self, account: [u8; 32], exponent: i8) {
		let coin = ChainCoin { instance: 0, value: exponent, age: 0, locked_until: None };
		self.chain.best_state.coins.lock().insert(account, coin);
	}

	/// Holds back the next read of coins until the returned gate opens.
	fn hold_next_coin_read(&self) -> oneshot::Sender<()> {
		let (open, gate) = oneshot::channel();
		*self.chain.next_coin_read_gate.lock() = Some(gate);
		open
	}

	/// Lists the key of `entry`, which has the exponent `exponent`, first in `ring`.
	fn put_entry(&self, entry: &Asset, exponent: i8, ring: RingState) {
		let inclusion = MemberInclusion::Included { page: 0, position: 0, ring };
		let member = own_keys().member(entry).unwrap();
		self.chain.best_state.members.lock().insert(member, (exponent, inclusion));
	}

	/// A coin of exponent 2 that no block has shown.
	fn fresh_coin(&self) -> Asset {
		let exponents = [Exponent::new(2).unwrap()];
		let allocate = move |tx: &rusqlite::Transaction<'_>| {
			ledger::allocate(tx, PurseId::MAIN, AssetKind::Coin, &exponents)
		};
		block_on(self.wallet.db.write(allocate)).unwrap()[0]
	}

	/// Registers one transaction as the operation `id`.
	fn register(&self, id: u8, inputs: &[Asset], outputs: &[Asset]) -> DurableTxId {
		let engine = unbuilt_engine(self.wallet.db.clone());
		let assets = RecordAssets { inputs: inputs.to_vec(), outputs: outputs.to_vec() };
		let is_marked = |input: &Asset| self.wallet.view().mark(input).is_some();
		let admission = match inputs.first() {
			Some(Asset::PeerCoin(_)) => Admission::Import,
			Some(input) if is_marked(input) => Admission::Reclaim,
			_ => Admission::Ordinary,
		};
		let params = RecordParams::unbuilt(Call::Transfer, Retry::Until(NOW + 600)).to_params();
		let operation = OpKey::own([id; 32]);
		register_records(&engine, &operation, admission, vec![(assets, params)]).unwrap()[0]
	}

	/// A waiting claim of a peer's coin, registered before a block has shown the coin.
	fn claim(&self, id: u8) -> (DurableTxId, PeerCoin, Asset) {
		let (coin, output) = (peer_coin(id), self.fresh_coin());
		let claim = self.register(id, &[Asset::PeerCoin(coin.account())], &[output]);
		(claim, coin, output)
	}
}

fn own_keys() -> AssetKeys {
	AssetKeys::new(FixedSeed.entropy().unwrap(), block_on(load_vrf()).unwrap())
}

#[test]
fn a_coin_is_observed_at_the_best_block_with_its_exponent_age_and_lock() {
	let bench = Bench::new();
	let coin = bench.wallet.coin(3);
	let account = own_keys().coin_account(&coin).unwrap();
	let on_chain = ChainCoin { instance: 0, value: 3, age: 2, locked_until: Some(NOW + 5) };
	bench.chain.best_state.coins.lock().insert(account, on_chain);
	bench.chain.split_finalized_state();

	bench.observe();

	let observation = bench.observation(coin);
	assert_eq!(observation.observed, Observed::At(BlockRef { number: 12, hash: BEST_HASH.0 }));
	let expected =
		CoinOnChain { exponent: Exponent::new(3).unwrap(), age: 2, locked_until: Some(NOW + 5) };
	assert_eq!(observation.value, Some(ReadOutcome::Coin(CoinRead::Present(expected))));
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

	let observation = bench.observation(Asset::PeerCoin(coin.account()));
	assert_eq!(observation.value, Some(ReadOutcome::Coin(CoinRead::OtherInstance)));
}

#[test]
fn a_failed_read_never_reaches_the_ledger_as_absent() {
	let bench = Bench::new();
	let coin = bench.wallet.coin(3);
	bench.chain.failing.store(true, Ordering::SeqCst);
	bench.observe();
	let observation = bench.observation(coin);
	assert!(matches!(observation.observed, Observed::FailedSince(_)), "{observation:?}");
	assert_eq!(observation.value, Some(coin_read(3)), "the last stored value stands");
}

/// The connection drops before the last read of a round. Stored as unknown, the count
/// would keep a voucher from ever becoming ready by time, and a payment would count it
/// as missing.
#[test]
fn a_failed_read_of_the_unloaded_counts_keeps_the_stored_count() {
	let bench = Bench::new();
	let entry = bench.wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, entry_read(0));
	let EntryOnChain { revision, members, included, .. } = entry_in_ring(3);
	let ring = RingState { ring_index: 3, revision, members, included, immutable_since: None };
	bench.put_entry(&entry, 4, ring);
	bench.chain.best_state.unloaded.lock().insert((4, 3), 17);
	bench.observe();
	bench.chain.failing_unloaded_counts.store(true, Ordering::SeqCst);

	bench.observe();

	let counted = EntryOnChain { unloaded: Some(17), ..entry_in_ring(3) };
	let read = ReadOutcome::Entry(EntryRead::Included(counted));
	assert_eq!(bench.observation(entry).value, Some(read));
}

#[test]
fn an_entry_is_observed_in_its_ring_with_its_expiry_and_the_unloaded_count() {
	let bench = Bench::new();
	let entry = bench.wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, entry_read(0));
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
	let read = ReadOutcome::Entry(EntryRead::Included(expected));
	assert_eq!(bench.observation(entry).value, Some(read));
}

/// Another device unloaded the voucher. It must not count here any more, and the
/// coins of its unload still get their quality from its ring.
#[test]
fn an_unloaded_entry_keeps_its_place_in_the_ring() {
	let bench = Bench::new();
	let entry = bench.wallet.hold(PurseId::MAIN, AssetKind::Entry, 4, entry_read(0));
	let EntryOnChain { revision, members, included, .. } = entry_in_ring(0);
	let ring = RingState { ring_index: 0, revision, members, included, immutable_since: None };
	let inclusion = MemberInclusion::Included { page: 0, position: 0, ring };
	let state = &bench.chain.best_state;
	state.members.lock().insert(own_keys().member(&entry).unwrap(), (4, inclusion));
	state
		.aliases
		.lock()
		.insert(own_keys().alias(&entry).unwrap(), AliasState::Unloaded);

	bench.observe();

	let read = ReadOutcome::Entry(EntryRead::Unloaded(entry_in_ring(0)));
	assert_eq!(bench.observation(entry).value, Some(read));
}

/// Polls `round` until it waits for the read that a test holds back.
async fn run_until_gate<Round: Future>(round: &mut core::pin::Pin<&mut Round>, chain: &FakeChain) {
	while chain.next_coin_read_gate.lock().is_some() {
		assert!(poll!(round.as_mut()).is_pending(), "the round reads coins");
		std::thread::yield_now();
	}
}

/// A round over a large wallet takes a while, and the user waits for the import. The
/// round stores its reads later than the import, but it made them at an older block. A
/// coin that is there would look absent then.
#[test]
fn an_import_reads_its_coins_during_a_round_which_does_not_replace_them() {
	let bench = Bench::new();
	let (_, coin, _) = bench.claim(1);
	let (accounts, params) = ([coin.account()], chain_params());
	let peer_coin = Asset::PeerCoin(coin.account());
	let open_gate = bench.hold_next_coin_read();

	block_on(async {
		let mut round = pin!(bench.observer.observe(NOW, &params));
		run_until_gate(&mut round, &bench.chain).await;
		bench.put_coin(coin.account(), 5);
		*bench.chain.best.lock() = Some(13);
		bench.observer.refresh_peer_coins(&accounts, NOW, &params).await.unwrap();
		let view = bench.wallet.db.read(ledger::snapshot).await.unwrap();
		assert!(view.coin_on_chain(&peer_coin).is_some(), "the import did not wait");
		open_gate.send(()).unwrap();
		round.await.unwrap();
	});

	assert_eq!(bench.observation(peer_coin).value, Some(coin_read(5)));
}

/// The same with a slow import. The round that began after it has seen the newer block.
#[test]
fn a_slow_import_does_not_replace_what_a_later_round_stored() {
	let bench = Bench::new();
	let (_, coin, _) = bench.claim(1);
	let (accounts, params) = ([coin.account()], chain_params());
	let open_gate = bench.hold_next_coin_read();

	block_on(async {
		let mut import = pin!(bench.observer.refresh_peer_coins(&accounts, NOW, &params));
		run_until_gate(&mut import, &bench.chain).await;
		bench.put_coin(coin.account(), 5);
		*bench.chain.best.lock() = Some(13);
		bench.observer.observe(NOW, &params).await.unwrap();
		open_gate.send(()).unwrap();
		import.await.unwrap();
	});

	assert_eq!(bench.observation(Asset::PeerCoin(coin.account())).value, Some(coin_read(5)));
}

/// The first block was read before the peer's coin arrived. Its claim must not keep
/// the denomination that the import had to assume, or the payee records a wrong
/// amount.
#[test]
fn a_later_block_corrects_a_guessed_denomination() {
	let bench = Bench::new();
	let (_, coin, output) = bench.claim(1);
	let exponent = || bench.wallet.view().asset(&output).unwrap().exponent.get();
	bench.observe();
	assert_eq!(exponent(), 2);

	bench.put_coin(coin.account(), 5);
	bench.observe();

	assert_eq!(exponent(), 5);
}

/// The node still syncs, so nothing it shows is stored, and nothing may be concluded
/// from it.
#[test]
fn a_block_below_the_finalized_one_changes_nothing() {
	let bench = Bench::new();
	let (_, coin, output) = bench.claim(1);
	*bench.chain.finalized.lock() = Some(50);
	bench.observe();
	bench.put_coin(coin.account(), 5);
	*bench.chain.finalized.lock() = Some(40);

	bench.observe();

	let absent = ReadOutcome::Coin(CoinRead::Absent);
	let observation = bench.observation(Asset::PeerCoin(coin.account()));
	assert_eq!(observation.value, Some(absent));
	assert_eq!(bench.wallet.view().asset(&output).unwrap().exponent.get(), 2);
}

/// The ledger never deletes an asset, so without this every block would read each
/// coin the wallet ever held.
#[test]
fn an_asset_that_no_block_can_change_is_not_read_again() {
	let bench = Bench::new();
	let [open, spent, claimed] = [(); 3].map(|()| bench.wallet.coin(3));
	let spend = bench.register(1, &[spent], &[]);
	set_status(&bench.wallet.db, spend, "FINALIZED_SUCCESS", None);
	let never_minted = bench.fresh_coin();
	let mint = bench.register(2, &[], &[never_minted]);
	set_status(&bench.wallet.db, mint, "FAILURE", Some("EXPIRED"));
	block_on(bench.wallet.db.write(move |tx| {
		mark_disclosed(tx, &[claimed])?.expect("the coin is free");
		ledger::record_final_claims(tx, &[claimed], NOW)
	}))
	.unwrap();
	let (ended, _, _) = bench.claim(3);
	set_status(&bench.wallet.db, ended, "FAILURE", Some("EXPIRED"));
	let (_, waiting_coin, waiting_output) = bench.claim(4);

	let mut observed = find_observed_assets(&bench.wallet.view());

	observed.sort();
	let mut expected = vec![open, waiting_output, Asset::PeerCoin(waiting_coin.account())];
	expected.sort();
	assert_eq!(observed, expected);
}

/// The durability layer asks about a waiting transaction only every 30 seconds, so
/// F1 names each input that arrived.
#[test]
fn an_input_that_arrived_wakes_its_waiting_transaction() {
	let bench = Bench::new();
	let (claims, coins): (Vec<DurableTxId>, Vec<Asset>) = (1..=5)
		.map(|id| bench.claim(id))
		.map(|(claim, coin, _)| (claim, Asset::PeerCoin(coin.account())))
		.unzip();
	set_status(&bench.wallet.db, claims[4], "PENDING", None);
	let locked =
		CoinOnChain { exponent: Exponent::new(2).unwrap(), age: 0, locked_until: Some(NOW + 60) };
	let reads = HashMap::from([
		(coins[0], coin_read(2)),
		(coins[1], ReadOutcome::Coin(CoinRead::Absent)),
		(coins[2], ReadOutcome::Coin(CoinRead::OtherInstance)),
		(coins[3], ReadOutcome::Coin(CoinRead::Present(locked))),
		(coins[4], coin_read(2)),
	]);

	let arrived =
		wait_tags::find_arrived_inputs(&bench.wallet.view(), &reads, NOW, &chain_params());

	assert_eq!(arrived, [coins[0], coins[2]]);
}
