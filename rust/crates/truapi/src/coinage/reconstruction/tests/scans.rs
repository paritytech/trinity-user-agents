//! What a scan reads, and where it ends or goes on.

use core::pin::{Pin, pin};
use std::collections::HashMap;

use futures::{channel::oneshot, poll};
use subxt::utils::H256;

use super::*;
use crate::chain::HashAndNumber;

impl Bench {
	fn is_first_scan_done(&self, installation: InstallationId) -> bool {
		let view = self.wallet.view();
		let mut known = view.known_installations().iter();
		known.any(|known| known.id == installation && known.first_scan_done)
	}

	/// Stores the heads of a round of observation that read no asset.
	async fn observe_heads(&self, best: u64, finalized: u64) {
		let at = HashAndNumber { number: best, hash: H256([1; 32]) };
		let (coins, entries) = (HashMap::new(), HashMap::new());
		let reads = BlockReads { at, finalized, run: stack_run(), coins, entries };
		let observed = self.wallet.db.write(move |tx| record_observations(tx, &reads, NOW, 255));
		observed.await.unwrap();
	}

	/// Holds back the next read of coins until the returned gate opens.
	fn hold_next_coin_read(&self) -> oneshot::Sender<()> {
		let (open, gate) = oneshot::channel();
		*self.chain.next_coin_read_gate.lock() = Some(gate);
		open
	}

	/// How many assets the ledger holds, for a test that runs in `block_on` already.
	async fn count_assets(&self) -> usize {
		let view = self.wallet.db.read(ledger::snapshot).await.unwrap();
		view.all_assets().count()
	}

	/// Lets `scan` run until the gate holds back its read of coins.
	async fn run_until_held_back(&self, scan: &mut Pin<&mut impl Future>) {
		while self.chain.next_coin_read_gate.lock().is_some() {
			assert!(poll!(scan.as_mut()).is_pending(), "the scan reads coins");
			std::thread::yield_now();
		}
	}
}

#[test]
fn a_first_scan_adopts_what_an_installation_from_the_registry_holds() {
	let bench = Bench::listing(&[EARLIER]);
	let coin = earlier_coin(PurseId::MAIN, 3);
	bench.put_coin(coin);

	bench.start().unwrap();

	let view = bench.wallet.view();
	assert_eq!(view.asset(&coin).map(|record| record.exponent.get()), Some(5));
	assert_eq!(view.coin_on_chain(&coin).map(|coin| coin.age), Some(1));
	assert_eq!(bench.assets(PurseId::MAIN), [coin], "it counts before the next block");
	assert!(bench.is_first_scan_done(EARLIER));
}

/// The first scan does not wait until the transactions from before the reinstall have landed.
/// The deep search has to find what landed at a key that the first scan has read as empty.
#[test]
fn a_coin_that_lands_behind_a_finished_scan_is_found_by_the_deep_search() {
	let bench = Bench::listing(&[EARLIER]);
	bench.start().unwrap();
	let late_coin = earlier_coin(PurseId::MAIN, 1);
	bench.put_coin(late_coin);

	bench.search_deeper().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [late_coin]);
}

/// The deep search looks further than any scan before, which is where a wallet whose spent keys
/// left a long empty run keeps the rest.
#[test]
fn each_deep_search_reads_past_where_the_last_scan_stopped() {
	let bench = Bench::listing(&[EARLIER]);
	let (near, far) = (earlier_coin(PurseId::MAIN, 11), earlier_coin(PurseId::MAIN, 12));
	bench.put_coin(near);
	bench.put_coin(far);

	bench.start().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [], "the first scan stops after key 3");
	bench.search_deeper().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [near], "the deep search reads eight keys more");
	bench.search_deeper().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [near, far], "the next one goes further");
}

/// Only the first scan looks for unknown purses. If the deep search counted as one, nothing
/// would find them later.
#[test]
fn a_deep_search_runs_the_first_scan_of_a_new_installation_before() {
	let bench = Bench::listing(&[EARLIER]);
	let in_unknown_purse = earlier_coin(PurseId(1), 0);
	bench.put_coin(in_unknown_purse);

	bench.search_deeper().unwrap();

	assert_eq!(bench.assets(PurseId(1)), [in_unknown_purse]);
	assert!(bench.is_first_scan_done(EARLIER));
}

/// The first scans of a deep search can take minutes, and the core can read the registry
/// meanwhile. An installation that it adds then has had no first scan. Marked as scanned, its
/// unknown purses would never be found.
#[test]
fn an_installation_that_is_added_during_a_deep_search_still_gets_its_first_scan() {
	let bench = Bench::listing(&[EARLIER]);
	let in_unknown_purse = Asset::Coin { purse: PurseId(1), installation: OTHER, index: 0 };
	bench.put_coin(in_unknown_purse);
	let params = chain_params();
	let open_gate = bench.hold_next_coin_read();

	block_on(async {
		let mut deep_search = pin!(bench.reconstructor.run_deep_search(&params));
		bench.run_until_held_back(&mut deep_search).await;
		let added = bench.wallet.db.write(|tx| add_installations(tx, &[OTHER]));
		added.await.unwrap();
		open_gate.send(()).unwrap();
		deep_search.await.unwrap();
	});

	assert!(!bench.is_first_scan_done(OTHER));
	bench.start().unwrap();
	assert_eq!(bench.assets(PurseId(1)), [in_unknown_purse]);
}

/// Two scans at once would save their positions over each other, and a key that one of them had
/// read as empty would count as read for the other.
#[test]
fn a_deep_search_waits_for_the_scan_that_runs() {
	let bench = Bench::listing(&[EARLIER]);
	block_on(bench.reconstructor.add_registered_installations()).unwrap();
	let params = chain_params();
	let open_gate = bench.hold_next_coin_read();
	let late_coin = earlier_coin(PurseId::MAIN, 1);
	let account = bench.account(late_coin);

	block_on(async {
		let mut first_scan = pin!(bench.reconstructor.run_first_scans(&params));
		bench.run_until_held_back(&mut first_scan).await;
		bench.chain.best_state.coins.lock().insert(account, usable_coin());
		let mut deep_search = pin!(bench.reconstructor.run_deep_search(&params));
		// Only the first read of coins is held back. A deep search that does not wait ends
		// within these tries.
		for _ in 0..100 {
			assert!(poll!(deep_search.as_mut()).is_pending());
			std::thread::sleep(Duration::from_millis(1));
		}
		open_gate.send(()).unwrap();
		first_scan.await.unwrap();
		assert_eq!(bench.count_assets().await, 0, "its read was before the coin");
		deep_search.await.unwrap();
	});

	assert_eq!(bench.assets(PurseId::MAIN), [late_coin]);
}

/// Without a connection to Asset Hub the deep search still covers what an earlier read of the
/// registry named.
#[test]
fn a_deep_search_without_the_registry_covers_the_installations_already_known() {
	let mut bench = Bench::listing(&[EARLIER]);
	bench.start().unwrap();
	bench.keys = None;
	let coin = earlier_coin(PurseId::MAIN, 5);
	bench.put_coin(coin);

	bench.search_deeper().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

/// Nothing was searched then. Reported as done, it would tell the user that there is no more
/// money.
#[test]
fn a_deep_search_that_knows_no_installation_fails_without_the_registry() {
	let mut bench = Bench::listing(&[EARLIER]);
	bench.keys = None;

	let searched = bench.search_deeper();

	std::assert_matches!(searched, Err(ReconstructError::Registry(_)));
}

/// The registry lists the current installation once it is registered. Scanned like another one,
/// it would cost a full scan after each reinstall and keep the recovery open.
#[test]
fn the_current_installation_is_not_scanned_once_the_registry_lists_it() {
	let bench = Bench::listing(&[INSTALLATION]);
	bench.put_coin(Asset::Coin { purse: PurseId::MAIN, installation: INSTALLATION, index: 0 });

	bench.start().unwrap();

	assert_eq!(bench.wallet.view().known_installations(), []);
	assert_eq!(bench.wallet.view().all_assets().count(), 0);
}

/// An unload names only the alias, so an entry the wallet already unloaded is still a ring
/// member. Adopting it would count value that is gone. A suspended entry still has its
/// value.
#[test]
fn a_scan_skips_entries_whose_alias_is_unloaded() {
	let bench = Bench::listing(&[EARLIER]);
	let ring =
		RingState { ring_index: 3, revision: 1, members: 8, included: 8, immutable_since: None };
	let included = |position| MemberInclusion::Included { page: 0, position, ring };
	bench.put_entry(earlier_entry(0), 2, included(0));
	bench.put_entry(earlier_entry(1), 2, included(1));
	bench.put_entry(earlier_entry(2), 2, MemberInclusion::Onboarding);
	bench.put_entry(earlier_entry(3), 2, MemberInclusion::Suspended);
	let unloaded = bench.asset_keys().alias(&earlier_entry(0)).unwrap();
	let ring = RecyclerRing { exponent: Exponent::new(2).unwrap(), index: 3 };
	bench
		.chain
		.best_state
		.aliases
		.lock()
		.insert((ring, unloaded), AliasState::Unloaded);

	bench.start().unwrap();

	let held = [earlier_entry(1), earlier_entry(2), earlier_entry(3)];
	assert_eq!(bench.assets(PurseId::MAIN), held);
	let view = bench.wallet.view();
	assert_eq!(view.entry_in_ring(&earlier_entry(1)).map(|entry| entry.ring), Some(3));
}

/// The seed used these keys, so more can follow after them. A run of them must not read
/// as the end of the purse.
#[test]
fn a_key_with_a_coin_of_another_instance_does_not_end_a_scan() {
	let bench = Bench::listing(&[EARLIER]);
	let of_another_instance = ChainCoin { instance: 1, ..usable_coin() };
	let account = bench.account(earlier_coin(PurseId::MAIN, 3));
	bench.chain.best_state.coins.lock().insert(account, of_another_instance);
	let unusable_exponent = -1;
	bench.put_entry(earlier_entry(7), unusable_exponent, MemberInclusion::Onboarding);
	let coin = earlier_coin(PurseId::MAIN, 10);
	bench.put_coin(coin);

	bench.start().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

/// An installation is done only once every purse was read. The next scan finds the rest, and
/// does not need the keys that the first one read.
#[test]
fn a_scan_that_failed_is_finished_by_the_next_one() {
	let bench = Bench::listing(&[EARLIER, OTHER]);
	let main_coin = earlier_coin(PurseId::MAIN, 0);
	let (read_before, read_later) = (earlier_coin(PurseId(0), 0), earlier_coin(PurseId(0), 5));
	for coin in [main_coin, read_before, read_later] {
		bench.put_coin(coin);
	}
	bench.fail_read_of(earlier_coin(PurseId(0), 4));

	let stopped = bench.start();

	std::assert_matches!(stopped, Err(ReconstructError::Scan(_)));
	assert_eq!(bench.assets(PurseId::MAIN), [main_coin]);
	assert!(!bench.is_first_scan_done(EARLIER));
	assert!(!bench.is_first_scan_done(OTHER));

	bench.fail_read_of(read_before);
	bench.start().unwrap();

	assert_eq!(bench.assets(PurseId(0)), [read_before, read_later]);
	assert!(bench.is_first_scan_done(EARLIER));
	assert!(bench.is_first_scan_done(OTHER));
}

/// Read as an empty key, the entry would be lost, because the scan does not read it again.
#[test]
fn an_entry_whose_alias_cannot_be_read_stops_the_scan() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_entry(earlier_entry(1), 2, MemberInclusion::Onboarding);
	bench.chain.failing_aliases.store(true, Ordering::SeqCst);

	let stopped = bench.start();

	std::assert_matches!(stopped, Err(ReconstructError::Scan(_)));
	bench.chain.failing_aliases.store(false, Ordering::SeqCst);
	bench.start().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [earlier_entry(1)]);
}

/// The app starts often, and products create purses in between. A scan of each new purse at
/// the next start would read thousands of keys.
#[test]
fn the_first_scan_of_an_installation_runs_once() {
	let bench = Bench::listing(&[EARLIER]);
	bench.start().unwrap();
	for name in ["first", "second", "third"] {
		bench.create_purse(name);
	}
	bench.chain.failing.store(true, Ordering::SeqCst);

	bench.start().unwrap();
}

/// A reorganisation can drop what only the best block shows. The scan does not read the
/// key again, so the position after it must rest on finalized blocks.
#[test]
fn a_scan_reads_the_finalized_block() {
	let bench = Bench::listing(&[EARLIER]);
	bench.chain.split_finalized_state();
	bench.put_coin(earlier_coin(PurseId::MAIN, 0));

	bench.start().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), []);
}

/// A scan of several installations takes minutes, and a node keeps the state of a block for
/// about nine. A scan at one block would then fail in the middle.
#[test]
fn each_batch_is_read_at_the_finalized_block_of_its_moment() {
	let bench = Bench::listing(&[EARLIER]);
	block_on(bench.reconstructor.add_registered_installations()).unwrap();
	let [first, second] = [0, 4].map(|index| earlier_coin(PurseId::MAIN, index));
	bench.put_coin(first);
	bench.put_coin(second);
	let params = chain_params();
	*bench.chain.finalized.lock() = Some(20);
	let open_gate = bench.hold_next_coin_read();

	block_on(async {
		let mut scan = pin!(bench.reconstructor.run_first_scans(&params));
		bench.run_until_held_back(&mut scan).await;
		*bench.chain.finalized.lock() = Some(300);
		open_gate.send(()).unwrap();
		scan.await.unwrap();
	});

	let view = bench.wallet.view();
	let first_seen_in =
		|coin| view.coin_observation(&coin).unwrap().first_seen.map(|seen| seen.block);
	assert_eq!(first_seen_in(first), Some(20));
	assert_eq!(first_seen_in(second), Some(300));
}

/// A node that still syncs shows old blocks, in which newer coins are absent.
#[test]
fn a_node_that_is_behind_is_not_scanned() {
	let bench = Bench::listing(&[EARLIER]);
	block_on(bench.observe_heads(40, 30));
	*bench.chain.finalized.lock() = Some(29);

	let refused = bench.start();

	std::assert_matches!(refused, Err(ReconstructError::NodeBehind { finalized: 29 }));
	*bench.chain.finalized.lock() = Some(30);
	bench.start().unwrap();
}

/// The app can change to a node that still syncs in the middle of a scan. A newer coin would
/// count as absent there, and the scan does not read its key again.
#[test]
fn a_scan_stops_when_the_node_falls_behind_between_two_batches() {
	let bench = Bench::listing(&[EARLIER]);
	block_on(bench.reconstructor.add_registered_installations()).unwrap();
	let [first, second] = [0, 4].map(|index| earlier_coin(PurseId::MAIN, index));
	bench.put_coin(first);
	bench.put_coin(second);
	let params = chain_params();
	*bench.chain.finalized.lock() = Some(29);
	let open_gate = bench.hold_next_coin_read();

	let stopped = block_on(async {
		let mut scan = pin!(bench.reconstructor.run_first_scans(&params));
		bench.run_until_held_back(&mut scan).await;
		bench.observe_heads(40, 30).await;
		open_gate.send(()).unwrap();
		scan.await
	});

	std::assert_matches!(stopped, Err(ReconstructError::Scan(_)));
	assert_eq!(bench.assets(PurseId::MAIN), [first]);
	*bench.chain.finalized.lock() = Some(30);
	bench.start().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [first, second]);
}

/// Right after a reinstall no higher block was seen yet, so only the time of its block tells
/// that the node is hours behind. A finalized block of a node that is up to date is a minute
/// old at most.
#[test]
fn a_node_that_still_syncs_is_not_scanned() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId::MAIN, 0));
	*bench.chain.time.lock() = Some(NOW - 3_600);

	let refused = bench.start();

	std::assert_matches!(refused, Err(ReconstructError::BlockTooOld { .. }));
	assert!(!bench.is_first_scan_done(EARLIER));
	*bench.chain.time.lock() = Some(NOW - 300);
	bench.start().unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [earlier_coin(PurseId::MAIN, 0)]);
}

/// The list of such a node misses the newest installation, which usually holds the most money.
/// Taken for complete, it would let a new purse get the identifier of an old one.
#[test]
fn an_old_list_of_installations_is_refused() {
	let bench = Bench::with_registry(registered_installations_at(NOW - 3_600, &[EARLIER]));

	let refused = bench.start();

	std::assert_matches!(refused, Err(ReconstructError::BlockTooOld { .. }));
	assert_eq!(bench.wallet.view().known_installations(), []);
}
