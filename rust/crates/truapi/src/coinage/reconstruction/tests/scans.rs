//! What a scan reads, and where it ends or goes on.

use super::*;

#[test]
fn a_reconstruction_adopts_what_an_installation_from_the_registry_holds() {
	let bench = Bench::listing(&[EARLIER]);
	let coin = earlier_coin(PurseId::MAIN, 3);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	let view = bench.wallet.view();
	assert_eq!(view.asset(&coin).map(|record| record.exponent.get()), Some(5));
	assert_eq!(view.coin_on_chain(&coin).map(|coin| coin.age), Some(1));
	assert_eq!(bench.assets(PurseId::MAIN), [coin], "it counts before the next block");
	assert!(bench.is_first_scan_done(EARLIER));
}

/// Without a connection to Asset Hub the wallet still scans what an earlier read of the
/// registry named.
#[test]
fn a_failed_registry_read_still_scans_the_installations_already_known() {
	let mut bench = Bench::listing(&[EARLIER]);
	block_on(learn_installations(&bench.deps)).unwrap();
	bench.keys = None;
	let failed = block_on(learn_installations(&bench.deps));
	std::assert_matches!(failed, Err(ReconstructError::Registry(_)));

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert!(bench.is_first_scan_done(EARLIER));
}

/// The registry lists the current installation once it is registered. Scanned like an
/// earlier one, it would cost a full scan after each reinstall and keep the recovery open.
#[test]
fn the_current_installation_is_not_scanned_once_the_registry_lists_it() {
	let bench = Bench::listing(&[INSTALLATION]);
	bench.put_coin(Asset::Coin { purse: PurseId::MAIN, installation: INSTALLATION, index: 0 });

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.wallet.view().installations(), []);
	assert_eq!(bench.wallet.view().all_assets().count(), 0);
}

/// An unload names only the alias, so an entry the wallet already unloaded is still a ring
/// member. Adopting it would count value that is gone. A suspended entry still has its
/// value.
#[test]
fn a_reconstruction_skips_entries_whose_alias_is_unloaded() {
	let bench = Bench::listing(&[EARLIER]);
	let ring =
		RingState { ring_index: 3, revision: 1, members: 8, included: 8, immutable_since: None };
	let included = |position| MemberInclusion::Included { page: 0, position, ring };
	bench.put_entry(earlier_entry(0), 2, included(0));
	bench.put_entry(earlier_entry(1), 2, included(1));
	bench.put_entry(earlier_entry(2), 2, MemberInclusion::Onboarding);
	bench.put_entry(earlier_entry(3), 2, MemberInclusion::Suspended);
	let unloaded = asset_keys(&bench.deps).alias(&earlier_entry(0)).unwrap();
	bench.chain.best_state.aliases.lock().insert(unloaded, AliasState::Unloaded);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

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
	bench.put_coin_of_instance(earlier_coin(PurseId::MAIN, 3), 1);
	let unusable_exponent = -1;
	bench.put_entry(earlier_entry(7), unusable_exponent, MemberInclusion::Onboarding);
	let coin = earlier_coin(PurseId::MAIN, 10);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

/// An installation is done only once every purse was read. The next reconstruction finds
/// the rest, and does not need the keys that the first one read.
#[test]
fn a_scan_that_failed_is_finished_by_the_next_one() {
	let bench = Bench::listing(&[EARLIER, OTHER]);
	let main_coin = earlier_coin(PurseId::MAIN, 0);
	let (read_before, read_later) = (earlier_coin(PurseId(0), 0), earlier_coin(PurseId(0), 5));
	for coin in [main_coin, read_before, read_later] {
		bench.put_coin(coin);
	}
	bench.fail_read_of(earlier_coin(PurseId(0), 4));

	let stopped = bench.reconstruct(&ReconstructionScope::FIRST_SCAN);

	std::assert_matches!(stopped, Err(ReconstructError::Scan(_)));
	assert_eq!(bench.assets(PurseId::MAIN), [main_coin]);
	assert!(!bench.is_first_scan_done(EARLIER));
	assert!(!bench.is_first_scan_done(OTHER));

	bench.fail_read_of(read_before);
	block_on(reconstruct_default(&bench.deps, &chain_params(), NOW)).unwrap();

	assert_eq!(bench.assets(PurseId(0)), [read_before, read_later]);
	assert!(bench.is_first_scan_done(EARLIER));
	assert!(bench.is_first_scan_done(OTHER));
}

/// Read as an empty key, the entry would be lost, because no later scan reads it again.
#[test]
fn an_entry_whose_ring_cannot_be_read_stops_the_scan() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_entry(earlier_entry(1), 2, MemberInclusion::Onboarding);
	bench.chain.failing_inclusions.store(true, Ordering::SeqCst);

	let stopped = bench.reconstruct(&ReconstructionScope::FIRST_SCAN);

	std::assert_matches!(stopped, Err(ReconstructError::Scan(_)));
	bench.chain.failing_inclusions.store(false, Ordering::SeqCst);
	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [earlier_entry(1)]);
}

/// The app starts often, and products create purses in between. A scan of each new purse at
/// the next start would read thousands of keys.
#[test]
fn the_default_reconstruction_scans_an_installation_once() {
	let bench = Bench::listing(&[EARLIER]);
	block_on(learn_installations(&bench.deps)).unwrap();
	block_on(reconstruct_default(&bench.deps, &chain_params(), NOW)).unwrap();
	let store = &bench.wallet.db;
	for name in ["first", "second", "third"] {
		let created = store.write(|tx| create_purse(tx, name.to_owned(), Vec::new(), 0));
		block_on(created).unwrap();
	}
	bench.chain.failing.store(true, Ordering::SeqCst);

	block_on(reconstruct_default(&bench.deps, &chain_params(), NOW)).unwrap();
}

/// A deep scan looks further than the last scan stopped, which is where a wallet whose
/// spent indices left a long empty run keeps the rest.
#[test]
fn a_deep_scan_reads_past_where_the_last_scan_stopped() {
	let bench = Bench::listing(&[EARLIER]);
	let (near, far) = (earlier_coin(PurseId::MAIN, 6), earlier_coin(PurseId::MAIN, 13));
	bench.put_coin(near);
	bench.put_coin(far);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [], "the default scan stops after index 3");
	bench.reconstruct(&DEEP_WALK).unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [near], "the deep scan reads up to index 11");
	bench.reconstruct(&DEEP_WALK).unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [near, far], "the next one goes on from there");
}

/// Only the walk looks for unknown product purses. If a deep scan of the known ones counted
/// as the first scan, nothing would find the others later.
#[test]
fn a_scan_of_some_purses_does_not_count_as_the_first_scan() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId(0), 0));
	bench.put_coin(earlier_coin(PurseId(1), 0));

	for purses in [Purses::Known, Purses::These(vec![PurseId(1)])] {
		let scope = ReconstructionScope { purses, depth: ScanDepth::Deep };
		bench.reconstruct(&scope).unwrap();
	}

	assert!(!bench.is_first_scan_done(EARLIER));
	assert_eq!(bench.assets(PurseId(0)), []);
	assert_eq!(bench.assets(PurseId(1)), [earlier_coin(PurseId(1), 0)]);
}

/// A reorganisation can drop what only the best block shows. The scan does not read the
/// key again, so the position after it must rest on finalized blocks.
#[test]
fn a_scan_reads_the_finalized_block() {
	let bench = Bench::listing(&[EARLIER]);
	bench.chain.split_finalized_state();
	bench.put_coin(earlier_coin(PurseId::MAIN, 0));

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), []);
}

/// A node that still syncs shows old blocks, in which newer coins are absent.
#[test]
fn a_node_that_is_behind_is_not_scanned() {
	let bench = Bench::listing(&[EARLIER]);
	bench.observe_heads(40, 30, NOW);
	*bench.chain.finalized.lock() = Some(29);

	let refused = bench.reconstruct(&ReconstructionScope::FIRST_SCAN);

	std::assert_matches!(
		refused,
		Err(ReconstructError::NodeBehind { finalized: 29, highest_seen: 30 })
	);
	*bench.chain.finalized.lock() = Some(30);
	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();
}

/// Right after a reinstall no higher block was seen yet, so only the time of its block tells
/// that the node is hours behind. Newer coins would look absent, and no later scan reads
/// their keys again. A finalized block of a node that is up to date is some minutes old at
/// most.
#[test]
fn a_node_that_still_syncs_is_not_scanned() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId::MAIN, 0));
	*bench.chain.time.lock() = Some(NOW - 3_600);

	let refused = bench.reconstruct(&ReconstructionScope::FIRST_SCAN);

	std::assert_matches!(refused, Err(ReconstructError::BlockTooOld { .. }));
	assert!(!bench.is_first_scan_done(EARLIER));
	*bench.chain.time.lock() = Some(NOW - 300);
	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();
	assert_eq!(bench.assets(PurseId::MAIN), [earlier_coin(PurseId::MAIN, 0)]);
}

/// The first head came from a node that was a day behind. It caught up within a minute, so
/// hundreds of blocks were finalized since. A payment from right before the reinstall can
/// still land for some minutes.
#[test]
fn a_node_that_caught_up_quickly_does_not_shorten_the_wait_for_old_transactions() {
	let wallet = TestWallet { db: started_store(PrivacyPolicy::fastest()) };
	let bench = Bench::over(wallet, &[EARLIER]);
	bench.observe_heads(1_000, 990, NOW - 60);
	bench.observe_heads(44_000, 43_990, NOW);
	*bench.chain.finalized.lock() = Some(43_990);
	let longest_validity = chain_params().config().longest_validity().as_secs();

	let refused = bench.reconstruct(&ReconstructionScope::FIRST_SCAN);

	let needed = NOW - 60 + longest_validity;
	std::assert_matches!(
		refused,
		Err(ReconstructError::BlockTooOld { block_time: NOW, needed: found }) if found == needed
	);
	*bench.chain.time.lock() = Some(needed);
	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();
}
