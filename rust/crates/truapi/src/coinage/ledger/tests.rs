use futures::executor::block_on;
use parity_scale_codec::Encode;

use super::*;
use crate::{
	coinage::{
		Exponent, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, PurseId,
		operation::OpKey,
		testing::{INSTALLATION, peer_coin, stack_run, started_store},
	},
	installation::{InstallationId, load_or_create_installation_id},
	platform::StackRun,
	runtime::personhood::PersonhoodCollection,
	store::{Db, open_memory_core_db},
	test_support::test_run,
};

const PAGE_SIZE: u32 = 255;

fn exponent(raw: u8) -> Exponent {
	Exponent::new(raw).unwrap()
}

fn block(number: u32) -> BlockRef {
	BlockRef { number, hash: [number as u8; 32] }
}

/// A read that shows a coin of denomination `raw`.
fn coin_read(raw: u8) -> ReadOutcome {
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain {
		exponent: exponent(raw),
		age: 1,
		locked_until: None,
	}))
}

fn balanced() -> PrivacyPolicy {
	PrivacyPreset::Balanced.policy(&PrivacyThresholds::default())
}

fn most_private() -> PrivacyPolicy {
	PrivacyPreset::MostPrivate.policy(&PrivacyThresholds::default())
}

/// A store the layer has started on with the balanced policy.
fn ledger() -> Db {
	started_store(balanced())
}

fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).unwrap()
}

/// When [`first_start`] runs, in Unix seconds.
const FIRST_START: u64 = 50;

/// Starts the layer on `db`, with the purse backup `backup` if there is one.
fn first_start(db: &Db, policy: PrivacyPolicy, backup: Option<Vec<u8>>) -> Result<(), UndecodableBackup> {
	let start = db.write(move |tx| initialize_on_first_start(tx, &policy, backup.as_deref(), FIRST_START));
	block_on(start).unwrap()
}

/// A fresh coin of denomination `raw` in the main purse.
fn allocate_coin(db: &Db, raw: u8) -> Asset {
	let allocated =
		db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Coin, &[exponent(raw)]));
	block_on(allocated).unwrap()[0]
}

/// Stores `read` as made at the best block `at`, `now` seconds into Unix time,
/// while block 1 is finalized. Returns the observation that is stored then.
fn report(db: &Db, at: BlockRef, now: u64, subject: Subject, read: ReadOutcome) -> Observation {
	report_on_node(db, at, 1, now, subject, read)
}

/// The same for a node whose finalized block is `finalized`.
fn report_on_node(
	db: &Db,
	at: BlockRef,
	finalized: u32,
	now: u64,
	subject: Subject,
	read: ReadOutcome,
) -> Observation {
	report_in_run(db, stack_run(), at, finalized, now, subject, read)
}

/// The same for a node whose chains belong to `run`.
fn report_in_run(
	db: &Db,
	run: StackRun,
	at: BlockRef,
	finalized: u32,
	now: u64,
	subject: Subject,
	read: ReadOutcome,
) -> Observation {
	let reads = BlockReads { at, finalized, run, reads: vec![(subject, read)] };
	block_on(db.write(move |tx| record_observations(tx, &reads, now, PAGE_SIZE))).unwrap();
	view(db).observation(&subject).cloned().unwrap()
}

#[test]
fn allocation_never_reissues_an_index() {
	let db = ledger();
	let outputs = [exponent(3), exponent(1)];
	let first = block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Coin, &outputs))).unwrap();
	let second = block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Coin, &outputs))).unwrap();
	let entries = block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, AssetKind::Entry, &outputs))).unwrap();
	let indices = |assets: &[Asset]| -> Vec<u32> {
		assets
			.iter()
			.map(|asset| match asset {
				Asset::Coin { index, .. } | Asset::Entry { index, .. } => *index,
				Asset::PeerCoin(_) => unreachable!(),
			})
			.collect()
	};
	assert_eq!(indices(&first), [0, 1]);
	assert_eq!(indices(&second), [2, 3]);
	assert_eq!(indices(&entries), [0, 1], "coins and entries are separate trees");
	assert!(first.iter().all(|asset| asset.installation() == Some(INSTALLATION)));
	let snapshot = view(&db);
	assert_eq!(snapshot.asset(&second[0]).map(|record| record.exponent), Some(exponent(3)));
	assert_eq!(snapshot.assets(PurseId::MAIN).count(), 6);
}

#[test]
fn product_purses_count_up_and_skip_identifiers_already_known() {
	let db = ledger();
	let first = block_on(db.write(|tx| create_purse(tx, "a".into(), vec![1], 10))).unwrap();
	let second = block_on(db.write(|tx| create_purse(tx, "b".into(), vec![2], 11))).unwrap();
	assert_eq!((first, second), (PurseId(0), PurseId(1)));
	let found = AssetRecord {
		asset: Asset::Coin { purse: PurseId(7), installation: InstallationId([1; 32]), index: 0 },
		exponent: exponent(0),
	};
	block_on(db.write(move |tx| record_found_assets(tx, block(1), &[(found, coin_read(0))], 0, PAGE_SIZE)))
		.unwrap();
	let third = block_on(db.write(|tx| create_purse(tx, "c".into(), Vec::new(), 12))).unwrap();
	assert_eq!(third, PurseId(8));
	let record = view(&db).purse(PurseId(1)).cloned().unwrap();
	assert_eq!(record, PurseRecord { id: PurseId(1), name: "b".into(), created: 11, tag: vec![2], state: PurseState::Open });
}

#[test]
fn a_purse_state_only_moves_forward_and_resolves_to_an_open_purse() {
	let db = ledger();
	let a = block_on(db.write(|tx| create_purse(tx, "a".into(), Vec::new(), 0))).unwrap();
	let b = block_on(db.write(|tx| create_purse(tx, "b".into(), Vec::new(), 0))).unwrap();
	let delete = |purse, into| block_on(db.write(move |tx| begin_delete(tx, purse, into))).unwrap();
	assert_eq!(delete(PurseId::MAIN, a), Err(PurseDeletionError::MainPurse));
	assert_eq!(delete(a, a), Err(PurseDeletionError::PurseNotFound));
	assert_eq!(delete(a, PurseId(99)), Err(PurseDeletionError::PurseNotFound));
	assert_eq!(delete(a, b), Ok(()));
	assert_eq!(delete(a, b), Err(PurseDeletionError::DeletionOpen));
	assert_eq!(delete(b, a), Err(PurseDeletionError::PurseNotFound), "a deleting purse is no target");
	block_on(db.write(move |tx| close_purse(tx, a))).unwrap();
	assert_eq!(delete(a, b), Err(PurseDeletionError::PurseNotFound), "a closed purse never reopens");
	assert_eq!(delete(b, PurseId::MAIN), Ok(()));
	let snapshot = view(&db);
	assert_eq!(snapshot.purse(a).map(|purse| purse.state), Some(PurseState::Closed { drained_into: b }));
	assert_eq!(snapshot.resolve_purse(a), PurseId::MAIN);
	assert_eq!(snapshot.resolve_purse(PurseId::MAIN), PurseId::MAIN);
}

/// A found asset counts at once, so the balance does not miss it until the
/// next block. The scan reads an older block than observation does, so it must
/// not replace what observation stored for an asset the ledger already holds.
#[test]
fn a_found_asset_is_stored_with_the_value_the_scan_read() {
	let db = ledger();
	let known = allocate_coin(&db, 2);
	report(&db, block(20), 100, Subject::Asset(known), coin_read(2));
	let new = Asset::Coin { purse: PurseId::MAIN, installation: InstallationId([1; 32]), index: 4 };
	let found = [
		(AssetRecord { asset: known, exponent: exponent(3) }, coin_read(3)),
		(AssetRecord { asset: new, exponent: exponent(5) }, coin_read(5)),
	];
	block_on(db.write(move |tx| record_found_assets(tx, block(10), &found, 0, PAGE_SIZE))).unwrap();
	let stored = view(&db);
	let observed = |asset| stored.observation(&Subject::Asset(asset)).cloned().unwrap();
	assert_eq!(observed(new).observed, Observed::At(block(10)));
	assert_eq!(observed(new).value, Some(coin_read(5)));
	assert_eq!(observed(known).observed, Observed::At(block(20)));
	assert_eq!(observed(known).value, Some(coin_read(2)));
	assert_eq!(stored.asset(&known).map(|record| record.exponent), Some(exponent(2)));
}

#[test]
fn a_failed_read_never_overwrites_a_stored_value() {
	let db = ledger();
	let coin = Subject::Asset(allocate_coin(&db, 2));
	report(&db, block(10), 100, coin, coin_read(2));
	let failed = report(&db, block(11), 200, coin, ReadOutcome::Failed);
	assert_eq!(failed.observed, Observed::FailedSince(block(10)));
	assert_eq!(failed.value, Some(coin_read(2)));
}

/// A reorganisation can lead to a best chain with fewer blocks. A coin that
/// this chain does not hold must leave the balance at once. But no
/// reorganisation goes below a finalized block. A best block below it comes
/// from a node that is still syncing and does not know the newest coins.
#[test]
fn only_a_block_below_the_finalized_one_is_ignored() {
	let db = ledger();
	let coin = Subject::Asset(allocate_coin(&db, 2));
	let absent = ReadOutcome::Coin(CoinRead::Absent);
	report_on_node(&db, block(10), 7, 100, coin, coin_read(2));

	let shorter_chain = report_on_node(&db, block(8), 7, 200, coin, absent.clone());
	assert_eq!(shorter_chain.observed, Observed::At(block(8)));
	assert_eq!(shorter_chain.value, Some(absent.clone()));

	report_on_node(&db, block(12), 9, 300, coin, coin_read(2));
	let node_behind = report_on_node(&db, block(8), 5, 400, coin, absent.clone());
	assert_eq!(node_behind.observed, Observed::FailedSince(block(12)));
	assert_eq!(node_behind.value, Some(coin_read(2)));

	let finalized_block = report_on_node(&db, block(9), 5, 500, coin, absent.clone());
	assert_eq!(finalized_block.value, Some(absent));
}

/// The operator of a test network can restart its chains, which then count from
/// block zero again. The host keeps its database. With the old height, a new
/// top-up would not show until the new chain is as long as the old one.
#[test]
fn a_chain_that_was_wiped_is_observed_from_its_first_blocks() {
	let db = ledger();
	let coin = Subject::Asset(allocate_coin(&db, 2));
	let absent = ReadOutcome::Coin(CoinRead::Absent);
	report_on_node(&db, block(3_000_000), 3_000_000, 100, coin, absent);

	let wiped = test_run([1; 32]);
	let new_chain = report_in_run(&db, wiped, block(500), 490, 200, coin, coin_read(2));

	assert_eq!(new_chain.observed, Observed::At(block(500)));
	assert_eq!(new_chain.value, Some(coin_read(2)));
}

/// Whether an absent coin is gone or has not arrived yet depends on whether a
/// block has shown it before, so the first sight stays after the coin left.
#[test]
fn the_first_block_that_shows_an_asset_is_kept() {
	let db = ledger();
	let coin = Subject::Asset(allocate_coin(&db, 2));
	let foreign = report(&db, block(10), 100, coin, ReadOutcome::Coin(CoinRead::OtherInstance));
	assert_eq!(foreign.first_seen, None, "a coin of another instance is not this asset");
	report(&db, block(11), 200, coin, coin_read(2));
	report(&db, block(12), 300, coin, coin_read(2));
	let spent = report(&db, block(13), 400, coin, ReadOutcome::Coin(CoinRead::Absent));
	assert_eq!(spent.first_seen, Some(FirstSeen { block: 11, at: 200 }));

	let entry =
		Subject::Asset(Asset::Entry { purse: PurseId::MAIN, installation: INSTALLATION, index: 0 });
	let unknown = report(&db, block(14), 500, entry, ReadOutcome::Entry(EntryRead::Absent));
	assert_eq!(unknown.first_seen, None);
	let onboarding = report(&db, block(15), 600, entry, ReadOutcome::Entry(EntryRead::Onboarding));
	assert_eq!(onboarding.first_seen, Some(FirstSeen { block: 15, at: 600 }));
}

#[test]
fn a_failed_first_read_leaves_an_asset_never_observed() {
	let db = ledger();
	let coin = Subject::Asset(Asset::PeerCoin([4; 32]));
	let stored = report(&db, block(5), 0, coin, ReadOutcome::Failed);
	let nothing =
		Observation { observed: Observed::Never, value: None, included_at: None, first_seen: None };
	assert_eq!(stored, nothing);
}

#[test]
fn an_entry_records_when_its_key_was_first_seen_included() {
	let db = ledger();
	let entry = block_on(db.write(|tx| allocate(tx, PurseId::MAIN, AssetKind::Entry, &[exponent(4)])))
		.unwrap()[0];
	let in_ring = |included| EntryOnChain {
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
	};
	let included_at = |at: u32, now: u64, included: u32| {
		let read = ReadOutcome::Entry(EntryRead::Included(in_ring(included)));
		report(&db, block(at), now, Subject::Asset(entry), read).included_at
	};
	assert_eq!(included_at(1, 100, 4), None, "position 3 of page 1 is place 258, not yet included");
	assert_eq!(included_at(2, 200, 259), Some(200));
	assert_eq!(included_at(3, 300, 300), Some(200), "the first inclusion instant stays");
}

#[test]
fn a_committed_mark_is_never_released() {
	let db = ledger();
	let coins = block_on(db.write(|tx| {
		allocate(tx, PurseId::MAIN, AssetKind::Coin, &[exponent(0), exponent(1)])
	}))
	.unwrap();
	let [first, second] = [coins[0], coins[1]];
	assert_eq!(block_on(db.write(move |tx| mark_disclosed(tx, &[first, second]))).unwrap(), Ok(()));
	assert_eq!(block_on(db.write(move |tx| mark_disclosed(tx, &[second]))).unwrap(), Err(second));
	block_on(db.write(move |tx| commit_marks(tx, &[first]))).unwrap();
	assert_eq!(block_on(db.read(uncommitted_assets)).unwrap(), [second]);
	block_on(db.write(move |tx| delete_uncommitted_marks(tx, &[first, second]))).unwrap();
	let snapshot = view(&db);
	assert_eq!((snapshot.mark(&first), snapshot.mark(&second)), (Some(Mark::Committed), None));
}

/// A payment reads as claimed for good from this moment on, so a repeated
/// report of the same claim must not move it.
#[test]
fn the_time_a_claim_became_final_is_kept() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	block_on(db.write(move |tx| mark_disclosed(tx, &[coin]))).unwrap().unwrap();
	block_on(db.write(move |tx| commit_marks(tx, &[coin]))).unwrap();
	assert_eq!(view(&db).claimed_at(&coin), None);
	block_on(db.write(move |tx| record_final_claims(tx, &[coin], 100))).unwrap();
	block_on(db.write(move |tx| record_final_claims(tx, &[coin], 200))).unwrap();
	assert_eq!(view(&db).claimed_at(&coin), Some(100));
	assert_eq!(view(&db).mark(&coin), Some(Mark::Committed));
}

#[test]
fn earlier_installations_count_toward_the_main_purse() {
	let db = ledger();
	let earlier = InstallationId([1; 32]);
	let found = AssetRecord {
		asset: Asset::Entry { purse: PurseId(3), installation: earlier, index: 5 },
		exponent: exponent(2),
	};
	block_on(db.write(move |tx| {
		add_installations(tx, &[earlier])?;
		record_found_assets(tx, block(1), &[(found, ReadOutcome::Entry(EntryRead::Onboarding))], 0, PAGE_SIZE)
	}))
	.unwrap();
	let current = block_on(db.write(|tx| allocate(tx, PurseId(3), AssetKind::Coin, &[exponent(0)])))
		.unwrap()[0];
	let snapshot = view(&db);
	let assets = |purse| snapshot.assets(purse).map(|record| record.asset).collect::<Vec<_>>();
	assert_eq!(assets(PurseId::MAIN), [found.asset]);
	assert_eq!(assets(PurseId(3)), [current]);
	let known: Vec<_> = snapshot.installations().iter().map(|(id, _)| *id).collect();
	assert_eq!(known, [earlier]);
	assert_eq!(snapshot.current_installation(), Some(INSTALLATION));
}

#[test]
fn the_policy_and_the_purse_backup_round_trip() {
	let db = ledger();
	assert_eq!(view(&db).policy(), &balanced());
	block_on(db.write(|tx| set_policy(tx, &most_private()))).unwrap();
	assert_eq!(view(&db).policy(), &most_private());
	block_on(db.write(|tx| create_purse(tx, "tickets".into(), b"product".to_vec(), 7).map(|_| ()))).unwrap();
	let backup = block_on(db.read(purse_backup)).unwrap();
	let restored = open_memory_core_db();
	first_start(&restored, PrivacyPolicy::fastest(), Some(backup)).unwrap();
	let purse = view(&restored).purse(PurseId(0)).cloned().unwrap();
	assert_eq!(purse.name, "tickets");
	assert_eq!(purse.tag, b"product");
	let next = block_on(restored.write(|tx| create_purse(tx, "next".into(), Vec::new(), 8))).unwrap();
	assert_eq!(next, PurseId(1), "allocation continues past every restored identifier");
	let refused = first_start(&open_memory_core_db(), PrivacyPolicy::fastest(), Some(vec![0xff]));
	assert_eq!(refused, Err(UndecodableBackup));
}

/// The new store has no operation that would finish the deletion. A purse that
/// came back in deletion could never be spent from, drained or deleted again.
#[test]
fn a_purse_in_deletion_comes_back_open_from_its_backup() {
	let db = ledger();
	let purse = block_on(db.write(|tx| create_purse(tx, "tickets".into(), Vec::new(), 7))).unwrap();
	block_on(db.write(move |tx| begin_delete(tx, purse, PurseId::MAIN))).unwrap().unwrap();
	let backup = block_on(db.read(purse_backup)).unwrap();

	let restored = open_memory_core_db();
	first_start(&restored, PrivacyPolicy::fastest(), Some(backup)).unwrap();

	let state = view(&restored).purse(purse).map(|record| record.state);
	assert_eq!(state, Some(PurseState::Open));
}

/// A backup outlives the store, and a later version of the core has to read it.
#[test]
fn a_purse_backup_keeps_its_bytes() {
	let tickets = PurseRecord {
		id: PurseId(3),
		name: "tickets".into(),
		created: 7,
		tag: b"product".to_vec(),
		state: PurseState::Closed { drained_into: PurseId::MAIN },
	};
	let backup = vec![tickets.clone(), PurseRecord { state: PurseState::Open, ..tickets }].encode();
	let (id, name) = ("03000000", "1c7469636b657473");
	let (created, tag) = ("0700000000000000", "1c70726f64756374");
	let fields = format!("{id}{name}{created}{tag}");
	assert_eq!(hex::encode(backup), format!("08{fields}02ffffffff{fields}00"));
}

/// A policy whose setting is not known must not pass for one that spends
/// held-back value without asking.
#[test]
fn a_stored_policy_with_an_unknown_setting_is_an_error() {
	let db = ledger();
	let mut stored = PrivacyPolicy::fastest().encode();
	let held_back_for_products = stored.len() - 2;
	stored[held_back_for_products] = 3;
	let policy = stored.clone();
	block_on(db.write(move |tx| {
		tx.execute("UPDATE coinage_setting SET value = ?1 WHERE name = 'policy'", [policy])?;
		Ok::<_, DbError>(())
	}))
	.unwrap();

	let read = block_on(db.read(snapshot));

	assert!(read.is_err(), "the setting 3 is not known: {read:?}");
}

/// The core stores the installation id before coinage starts. If the id
/// decided whether the first start still has to run, nothing would ever
/// restore the purse backup.
#[test]
fn the_first_start_stores_policy_and_backup_when_the_id_exists() {
	let db = open_memory_core_db();
	block_on(db.write(|tx| load_or_create_installation_id(tx, INSTALLATION))).unwrap();
	let tickets = PurseRecord { id: PurseId(3), name: "tickets".into(), ..PurseRecord::main(7) };
	assert!(!block_on(db.read(has_started)).unwrap());

	first_start(&db, most_private(), Some(vec![tickets.clone()].encode())).unwrap();
	let started = view(&db);
	assert_eq!(started.policy(), &most_private());
	assert_eq!(started.purse(PurseId(3)), Some(&tickets));
	assert_eq!(started.purse(PurseId::MAIN), Some(&PurseRecord::main(FIRST_START)));
	assert!(block_on(db.read(has_started)).unwrap());

	first_start(&db, balanced(), None).unwrap();
	assert_eq!(view(&db).policy(), &most_private(), "a later start keeps the stored policy");
}

#[test]
fn operation_ids_count_up() {
	let db = ledger();
	let first = block_on(db.write(next_operation_id)).unwrap();
	let second = block_on(db.write(next_operation_id)).unwrap();
	assert_ne!(first, second);
	assert_eq!(second[..8], 1u64.to_le_bytes());
}

/// A product can repeat a top-up whose first claim failed. The cleanup after
/// the failed claim must leave the key that the second claim signs with.
#[test]
fn the_end_of_a_claim_deletes_only_its_own_key() {
	let db = ledger();
	let coin = peer_coin(5);
	let account = coin.account();
	let claim = |id| OpKey { scope: b"product".to_vec(), id: [id; 32] };
	let store = |id| {
		let coins = [coin.clone()];
		block_on(db.write(move |tx| store_peer_secrets(tx, &claim(id), &coins))).unwrap();
	};
	let stored = |id| {
		block_on(db.read(move |conn| read_peer_secret(conn, &claim(id), &account))).unwrap()
	};
	store(1);
	assert_eq!(stored(2), None, "the second claim has no key yet");
	store(2);
	block_on(db.write(move |tx| delete_peer_secrets(tx, &[(claim(1), account)]))).unwrap();
	assert_eq!(stored(1), None);
	assert_eq!(stored(2), Some(coin.secret().clone()));
}

fn allowance(tokens: u32) -> UnloadAllowance {
	UnloadAllowance { collection: PersonhoodCollection::People, tokens }
}

/// The allowance follows the unload fee, so a failed read must keep the last
/// value rather than leave the wallet without free tokens.
#[test]
fn the_allowance_is_the_last_value_read() {
	let db = ledger();
	let allowance_after = |at: u32, read: Read| {
		report(&db, block(at), 100, Subject::UnloadAllowance, read);
		view(&db).unload_allowance()
	};
	assert_eq!(view(&db).unload_allowance(), None, "nothing is known before the first read");
	assert_eq!(allowance_after(10, ReadOutcome::UnloadAllowance(allowance(20))), Some(allowance(20)));
	assert_eq!(allowance_after(11, ReadOutcome::Failed), Some(allowance(20)));
	assert_eq!(allowance_after(12, ReadOutcome::UnloadAllowance(allowance(7))), Some(allowance(7)));
}
