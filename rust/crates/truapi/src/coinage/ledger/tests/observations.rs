//! How a new read changes what is stored about an asset, and when it writes.

use std::collections::HashMap;

use super::*;
use crate::{coinage::testing::stack_run, platform::StackRun, test_support::test_run};

/// The reads that a node answers at the best block `at`, while its finalized block
/// is block 1.
fn reads_at(at: HashAndNumber) -> BlockReads {
	let (coins, entries) = (HashMap::new(), HashMap::new());
	BlockReads { at, finalized: 1, run: stack_run(), coins, entries }
}

/// Reads of the coin `coin` alone.
fn coin_reads(at: HashAndNumber, coin: Asset, read: Result<CoinRead, ReadFailed>) -> BlockReads {
	BlockReads { coins: HashMap::from([(coin, read)]), ..reads_at(at) }
}

/// Stores `reads` as made at `now`, and returns how many rows that changed.
fn count_changed_rows(db: &Db, reads: BlockReads, now: u64) -> u64 {
	let write = db.write(move |tx| {
		let before = tx.total_changes();
		record_observations(tx, &reads, now, PAGE_SIZE)?;
		Ok(tx.total_changes() - before)
	});
	block_on(write).unwrap()
}

/// Stores `reads` as made at `now`, and returns what is stored about `coin` then.
fn observe_coin(db: &Db, reads: BlockReads, now: u64) -> Observation<CoinRead> {
	let coin = *reads.coins.keys().next().unwrap();
	count_changed_rows(db, reads, now);
	view(db).coin_observation(&coin).copied().unwrap()
}

/// Stores a read of `entry`, made at the block `at` at `now`, and returns what is
/// stored about the entry then.
fn observe_entry(
	db: &Db,
	at: HashAndNumber,
	now: u64,
	entry: Asset,
	read: EntryRead,
) -> EntryObservation {
	let reads = BlockReads { entries: HashMap::from([(entry, Ok(read))]), ..reads_at(at) };
	count_changed_rows(db, reads, now);
	view(db).entry_observation(&entry).copied().unwrap()
}

fn allocate_entry(db: &Db) -> Asset {
	allocate_assets(db, AssetKind::Entry, vec![Some(exponent(4))])[0]
}

/// An entry at position 3 of page 1, whose ring's root includes `included` keys.
fn entry_in_ring(included: u32) -> EntryRead {
	EntryRead::Included(EntryOnChain {
		ring: 0,
		revision: 1,
		page: 1,
		position: 3,
		members: 300,
		included,
		closed: false,
		expires_at: None,
		locked_until: None,
		unloaded: None,
	})
}

/// A found asset counts at once, so the balance does not miss it until the
/// next block. The scan reads an older block than observation does, so it must
/// not replace what observation stored for an asset the ledger already holds.
#[test]
fn a_found_asset_is_stored_with_the_value_the_scan_read() {
	let db = ledger();
	let known = allocate_coin(&db, 2);
	observe_coin(&db, coin_reads(block(20), known, Ok(coin_read(2))), 100);
	let installation = InstallationId([1; 32]);
	let coin = Asset::Coin { purse: PurseId::MAIN, installation, index: 4 };
	let entry = Asset::Entry { purse: PurseId::MAIN, installation, index: 5 };
	let found = FoundAssets {
		at: block(10),
		coins: vec![(known, coin_on_chain(3)), (coin, coin_on_chain(5))],
		entries: vec![(AssetRecord { asset: entry, exponent: exponent(6) }, entry_in_ring(300))],
	};
	block_on(db.write(move |tx| record_found_assets(tx, &found, 50, PAGE_SIZE))).unwrap();

	let stored = view(&db);
	let first_seen = Some(FirstSeen { block: 10, at: 50 });
	let observed = Observed::UpToDate;
	assert_eq!(
		stored.coin_observation(&coin),
		Some(&Observation { value: coin_read(5), observed, first_seen })
	);
	let observation = Observation { value: entry_in_ring(300), observed, first_seen };
	assert_eq!(
		stored.entry_observation(&entry),
		Some(&EntryObservation { observation, included_at: Some(50) })
	);
	let known_value = stored.coin_observation(&known).map(|observation| observation.value);
	assert_eq!(known_value, Some(coin_read(2)));
	assert_eq!(stored.asset(&known).map(|record| record.exponent), Some(exponent(2)));
	assert_eq!(stored.asset(&entry).map(|record| record.exponent), Some(exponent(6)));
}

/// Observation reads only assets whose exponent is known. So the output of a claim
/// would stay out of the balance for good if the scan did not fill in its value.
#[test]
fn a_scan_fills_in_the_missing_exponent_of_a_claimed_coin() {
	let db = ledger();
	let claimed = allocate_assets(&db, AssetKind::Coin, vec![None])[0];
	let coins = vec![(claimed, coin_on_chain(5))];
	let found = FoundAssets { at: block(10), coins, entries: Vec::new() };
	block_on(db.write(move |tx| record_found_assets(tx, &found, 50, PAGE_SIZE))).unwrap();

	let stored = view(&db);
	assert_eq!(stored.asset(&claimed).map(|record| record.exponent), Some(exponent(5)));
	let value = stored.coin_observation(&claimed).map(|observation| observation.value);
	assert_eq!(value, Some(coin_read(5)));
}

#[test]
fn a_failed_read_never_overwrites_a_stored_value() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	observe_coin(&db, coin_reads(block(10), coin, Ok(coin_read(2))), 100);
	let failed = observe_coin(&db, coin_reads(block(11), coin, Err(ReadFailed)), 200);
	assert_eq!(failed.observed, Observed::Stale);
	assert_eq!(failed.value, coin_read(2));
	let read_again = observe_coin(&db, coin_reads(block(12), coin, Ok(coin_read(2))), 300);
	assert_eq!(read_again.observed, Observed::UpToDate);
}

/// A failed read says nothing about the ring, so the entry must stay ready when it
/// was ready before.
#[test]
fn a_failed_read_of_an_entry_keeps_when_its_key_was_included() {
	let db = ledger();
	let entry = allocate_entry(&db);
	let stored = observe_entry(&db, block(10), 100, entry, entry_in_ring(300));
	let failed =
		BlockReads { entries: HashMap::from([(entry, Err(ReadFailed))]), ..reads_at(block(11)) };
	count_changed_rows(&db, failed, 200);
	let observation = Observation { observed: Observed::Stale, ..stored.observation };
	let expected = EntryObservation { observation, included_at: Some(100) };
	assert_eq!(view(&db).entry_observation(&entry), Some(&expected));
}

/// A reorganisation can lead to a best chain with fewer blocks. A coin that
/// this chain does not hold must leave the balance at once. But no
/// reorganisation goes below a finalized block. A best block below it comes
/// from a node that is still syncing and does not know the newest coins.
#[test]
fn only_a_block_below_the_finalized_one_is_ignored() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	let observe = |at, finalized, now, read| {
		observe_coin(&db, BlockReads { finalized, ..coin_reads(block(at), coin, Ok(read)) }, now)
	};
	observe(10, 7, 100, coin_read(2));

	let shorter_chain = observe(8, 7, 200, CoinRead::Absent);
	assert_eq!(shorter_chain.observed, Observed::UpToDate);
	assert_eq!(shorter_chain.value, CoinRead::Absent);

	observe(12, 9, 300, coin_read(2));
	let node_behind = observe(8, 5, 400, CoinRead::Absent);
	assert_eq!(node_behind.observed, Observed::Stale);
	assert_eq!(node_behind.value, coin_read(2));

	let finalized_block = observe(9, 5, 500, CoinRead::Absent);
	assert_eq!(finalized_block.value, CoinRead::Absent);

	let entry = allocate_entry(&db);
	observe_entry(&db, block(12), 600, entry, entry_in_ring(300));
	let node_behind = observe_entry(&db, block(8), 700, entry, EntryRead::Absent).observation;
	assert_eq!(node_behind.observed, Observed::Stale);
	assert_eq!(node_behind.value, entry_in_ring(300));
}

/// The operator of a test network can restart its chains, which then count from
/// block zero again. The host keeps its database. With the old height, a new
/// top-up would not show until the new chain is as long as the old one.
#[test]
fn a_chain_that_was_wiped_is_observed_from_its_first_blocks() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	let observe = |run: StackRun, number, finalized, read| {
		let at = HashAndNumber { number, hash: H256::zero() };
		observe_coin(&db, BlockReads { run, finalized, ..coin_reads(at, coin, Ok(read)) }, 100)
	};
	observe(stack_run(), 3_000_000, 3_000_000, CoinRead::Absent);

	let wiped = test_run([1; 32]);
	let new_chain = observe(wiped, 500, 490, coin_read(2));

	assert_eq!(new_chain.observed, Observed::UpToDate);
	assert_eq!(new_chain.value, coin_read(2));
}

/// Whether an absent coin is gone or has not arrived yet depends on whether a
/// block has shown it before, so the first sight stays after the coin left.
#[test]
fn the_first_block_that_shows_an_asset_is_kept() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	let observe =
		|at, now, read| observe_coin(&db, coin_reads(block(at), coin, Ok(read)), now).first_seen;
	let foreign = observe(10, 100, CoinRead::OtherInstance);
	assert_eq!(foreign, None, "a coin of another instance is not this asset");
	observe(11, 200, coin_read(2));
	observe(12, 300, coin_read(2));
	let spent = observe(13, 400, CoinRead::Absent);
	assert_eq!(spent, Some(FirstSeen { block: 11, at: 200 }));

	let entry = allocate_entry(&db);
	let unknown = observe_entry(&db, block(14), 500, entry, EntryRead::Absent);
	assert_eq!(unknown.observation.first_seen, None);
	let onboarding = observe_entry(&db, block(15), 600, entry, EntryRead::Onboarding);
	assert_eq!(onboarding.observation.first_seen, Some(FirstSeen { block: 15, at: 600 }));
}

/// The coin of a peer that has not been read yet must not look absent, because the
/// claim would then be given up.
#[test]
fn a_failed_first_read_leaves_an_asset_never_observed() {
	let db = ledger();
	let coin = Asset::PeerCoin([4; 32]);
	count_changed_rows(&db, coin_reads(block(5), coin, Err(ReadFailed)), 0);
	assert_eq!(view(&db).coin_observation(&coin), None);
}

#[test]
fn an_entry_records_when_its_key_was_first_seen_included() {
	let db = ledger();
	let entry = allocate_entry(&db);
	let included_at = |at, now, included| {
		observe_entry(&db, block(at), now, entry, entry_in_ring(included)).included_at
	};
	assert_eq!(
		included_at(1, 100, 4),
		None,
		"position 3 of page 1 has index 258, not yet included"
	);
	assert_eq!(included_at(2, 200, 259), Some(200));
	assert_eq!(included_at(3, 300, 300), Some(200), "the first inclusion instant stays");
}

/// The minutes that make an entry private count in one ring. In another ring they
/// start again, as on Android. Otherwise the entry would be unloaded right after it
/// came among members it has never been mixed with.
#[test]
fn an_entrys_waiting_time_starts_again_in_another_ring() {
	let db = ledger();
	let entry = allocate_entry(&db);
	let in_ring = |ring| crate::coinage::testing::entry_in_ring(ring);
	let included_at = |at: u8, read: EntryRead| {
		observe_entry(&db, block(at), u64::from(at) * 100, entry, read).included_at
	};

	assert_eq!(included_at(1, EntryRead::Included(in_ring(1))), Some(100));
	assert_eq!(included_at(2, EntryRead::Unloaded(in_ring(1))), Some(100), "the ring is the same");
	let not_in_root = EntryOnChain { included: 0, ..in_ring(2) };
	assert_eq!(included_at(3, EntryRead::Included(not_in_root)), None);
	assert_eq!(included_at(4, EntryRead::Included(in_ring(2))), Some(400));
	assert_eq!(included_at(5, EntryRead::Suspended), None);
	assert_eq!(included_at(6, EntryRead::Included(in_ring(3))), Some(600));
}

/// A block comes every two seconds and rarely changes anything. Rewriting each row
/// costs disk writes and wakes everyone who observes the table.
#[test]
fn a_block_that_shows_the_same_values_writes_no_row() {
	let db = ledger();
	let (coin, entry) = (allocate_coin(&db, 2), allocate_entry(&db));
	let reads = |at, raw| BlockReads {
		coins: HashMap::from([(coin, Ok(coin_read(raw)))]),
		entries: HashMap::from([(entry, Ok(entry_in_ring(300)))]),
		..reads_at(block(at))
	};
	count_changed_rows(&db, reads(10, 2), 100);
	assert_eq!(count_changed_rows(&db, reads(11, 2), 200), 0);
	assert_eq!(count_changed_rows(&db, reads(12, 3), 300), 1, "only the coin changed");
}

#[test]
fn a_read_that_keeps_failing_writes_its_row_once() {
	let db = ledger();
	let (coin, entry) = (allocate_coin(&db, 2), allocate_entry(&db));
	let failing = |at| BlockReads {
		coins: HashMap::from([(coin, Err(ReadFailed))]),
		entries: HashMap::from([(entry, Err(ReadFailed))]),
		..reads_at(block(at))
	};
	observe_coin(&db, coin_reads(block(10), coin, Ok(coin_read(2))), 100);
	observe_entry(&db, block(10), 100, entry, entry_in_ring(300));
	assert_eq!(count_changed_rows(&db, failing(11), 200), 2, "one row for each asset");
	assert_eq!(count_changed_rows(&db, failing(12), 300), 0);
}
