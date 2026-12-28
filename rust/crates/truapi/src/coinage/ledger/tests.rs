use futures::executor::block_on;
use parity_scale_codec::Encode;
use subxt::utils::H256;

use super::*;
use crate::{
	chain::HashAndNumber,
	coinage::{
		Exponent, PeerCoin, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, PurseId,
		operation::OpKey,
		testing::{INSTALLATION, peer_coin, store_with_policy},
	},
	installation::InstallationId,
	store::Db,
};

const PAGE_SIZE: u32 = 255;

fn exponent(raw: u8) -> Exponent {
	Exponent::new(raw).unwrap()
}

fn block(number: u8) -> HashAndNumber {
	HashAndNumber { number: u64::from(number), hash: H256([number; 32]) }
}

fn coin_on_chain(raw: u8) -> CoinOnChain {
	CoinOnChain { exponent: exponent(raw), age: 1, locked_until: None }
}

/// A read that shows a coin of denomination `raw`.
fn coin_read(raw: u8) -> CoinRead {
	CoinRead::Present(coin_on_chain(raw))
}

fn balanced() -> PrivacyPolicy {
	PrivacyPreset::Balanced.policy(&PrivacyThresholds::default())
}

/// A store of a user who chose the balanced policy.
fn ledger() -> Db {
	store_with_policy(balanced())
}

fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).unwrap()
}

/// Fresh assets of `kind` in the main purse, one for each of `outputs`.
fn allocate_assets(db: &Db, kind: AssetKind, outputs: Vec<Option<Exponent>>) -> Vec<Asset> {
	block_on(db.write(move |tx| allocate(tx, PurseId::MAIN, kind, &outputs))).unwrap()
}

/// A fresh coin of denomination `raw` in the main purse.
fn allocate_coin(db: &Db, raw: u8) -> Asset {
	allocate_assets(db, AssetKind::Coin, vec![Some(exponent(raw))])[0]
}

fn mark(db: &Db, assets: Vec<Asset>) -> Result<(), MarkError> {
	block_on(db.write_interactive(move |tx| mark_disclosed(tx, &assets)))
}

#[test]
fn allocation_never_reissues_an_index() {
	let db = ledger();
	let outputs = vec![Some(exponent(3)), Some(exponent(1))];
	let first = allocate_assets(&db, AssetKind::Coin, outputs.clone());
	let second = allocate_assets(&db, AssetKind::Coin, outputs.clone());
	let entries = allocate_assets(&db, AssetKind::Entry, outputs);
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

/// A claim reserves its output before a block shows what the peer's coin is
/// worth. With a made-up exponent, the balance would count value that is not
/// there, and a payment could select the output.
#[test]
fn an_output_without_an_exponent_is_left_out_of_every_read() {
	let db = ledger();
	let outputs = vec![Some(exponent(2)), None];
	let allocated = allocate_assets(&db, AssetKind::Coin, outputs);
	let [known, unknown] = [allocated[0], allocated[1]];

	let stored = view(&db);

	assert_eq!(stored.asset(&unknown), None);
	let all: Vec<Asset> = stored.all_assets().map(|record| record.asset).collect();
	assert_eq!(all, [known]);
	let in_purse: Vec<Asset> = stored.assets(PurseId::MAIN).map(|record| record.asset).collect();
	assert_eq!(in_purse, [known]);
	let next = allocate_coin(&db, 1);
	assert_ne!(next, unknown, "its index is taken all the same");
}

/// A retry or a restart can set the exponent again. The claim was built with the
/// first one, so that one stays.
#[test]
fn only_a_missing_exponent_can_be_set() {
	let db = ledger();
	let allocated = allocate_assets(&db, AssetKind::Coin, vec![None, None]);
	let [claimed, other] = [allocated[0], allocated[1]];
	let set = |raw| {
		block_on(db.write(move |tx| set_missing_exponent(tx, &claimed, exponent(raw)))).unwrap();
	};
	let stored_exponent = |coin| view(&db).asset(&coin).map(|record| record.exponent);

	set(5);
	assert_eq!(stored_exponent(claimed), Some(exponent(5)));
	assert_eq!(stored_exponent(other), None);
	set(6);
	assert_eq!(stored_exponent(claimed), Some(exponent(5)));
}

#[test]
fn a_committed_mark_is_never_released() {
	let db = ledger();
	let coins = allocate_assets(&db, AssetKind::Coin, vec![Some(exponent(0)), Some(exponent(1))]);
	let [first, second] = [coins[0], coins[1]];
	mark(&db, vec![first, second]).unwrap();
	let marked_again = mark(&db, vec![second]);
	std::assert_matches!(marked_again, Err(MarkError::AssetTaken(taken)) if taken == second);
	block_on(db.write(move |tx| commit_marks(tx, &[first]))).unwrap();
	assert_eq!(block_on(db.read(uncommitted_assets)).unwrap(), [second]);
	block_on(db.write(move |tx| delete_uncommitted_marks(tx, &[first, second]))).unwrap();
	let snapshot = view(&db);
	assert_eq!(snapshot.disclosure(&first), Some(Disclosure::Committed { claimed_at: None }));
	assert_eq!(snapshot.disclosure(&second), None);
}

/// Two exports can be open at once. Giving up one must not free the coins that
/// the other is about to hand out.
#[test]
fn the_uncommitted_mark_of_another_export_stays() {
	let db = ledger();
	let (released, reserved) = (allocate_coin(&db, 0), allocate_coin(&db, 1));
	mark(&db, vec![released, reserved]).unwrap();

	block_on(db.write(move |tx| delete_uncommitted_marks(tx, &[released]))).unwrap();

	let snapshot = view(&db);
	assert_eq!(snapshot.disclosure(&released), None);
	assert_eq!(snapshot.disclosure(&reserved), Some(Disclosure::Uncommitted));
}

/// A payment reads as claimed for good from this moment on, so a repeated
/// report of the same claim must not move it.
#[test]
fn the_time_a_claim_became_final_is_kept() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	mark(&db, vec![coin]).unwrap();
	block_on(db.write(move |tx| commit_marks(tx, &[coin]))).unwrap();
	assert_eq!(view(&db).claimed_at(&coin), None);
	block_on(db.write(move |tx| record_final_claims(tx, &[coin], 100))).unwrap();
	block_on(db.write(move |tx| record_final_claims(tx, &[coin], 200))).unwrap();
	assert_eq!(view(&db).claimed_at(&coin), Some(100));
	let claimed = Disclosure::Committed { claimed_at: Some(100) };
	assert_eq!(view(&db).disclosure(&coin), Some(claimed));
}

/// Nobody has the secret of a coin whose export is not committed, so nobody can
/// have claimed it.
#[test]
fn a_coin_with_an_uncommitted_mark_is_never_claimed() {
	let db = ledger();
	let coin = allocate_coin(&db, 2);
	mark(&db, vec![coin]).unwrap();
	block_on(db.write(move |tx| record_final_claims(tx, &[coin], 100))).unwrap();
	assert_eq!(view(&db).disclosure(&coin), Some(Disclosure::Uncommitted));
}

#[test]
fn other_installations_count_toward_the_main_purse() {
	let db = ledger();
	let other = InstallationId([1; 32]);
	let found = AssetRecord {
		asset: Asset::Entry { purse: PurseId(3), installation: other, index: 5 },
		exponent: exponent(2),
	};
	let entries = vec![(found, EntryRead::Onboarding)];
	let recovered = FoundAssets { at: block(1), coins: Vec::new(), entries };
	block_on(db.write(move |tx| {
		add_installations(tx, &[other])?;
		record_found_assets(tx, &recovered, 0, PAGE_SIZE)
	}))
	.unwrap();
	let outputs = [Some(exponent(0))];
	let current = block_on(db.write(move |tx| allocate(tx, PurseId(3), AssetKind::Coin, &outputs)))
		.unwrap()[0];
	let snapshot = view(&db);
	let assets = |purse| snapshot.assets(purse).map(|record| record.asset).collect::<Vec<_>>();
	assert_eq!(assets(PurseId::MAIN), [found.asset]);
	assert_eq!(assets(PurseId(3)), [current]);
	let known: Vec<_> = snapshot.known_installations().iter().map(|known| known.id).collect();
	assert_eq!(known, [other]);
	assert_eq!(snapshot.current_installation(), Some(INSTALLATION));
}

/// The list of installations is read again on each start, so adding one twice must
/// not make recovery scan it again.
#[test]
fn an_installation_that_is_added_again_keeps_its_scan_progress() {
	let db = ledger();
	let (scanned, new) = (InstallationId([1; 32]), InstallationId([2; 32]));
	block_on(db.write(move |tx| {
		add_installations(tx, &[new, scanned])?;
		mark_first_scan_done(tx, scanned)?;
		add_installations(tx, &[scanned, new])
	}))
	.unwrap();

	let expected = [
		KnownInstallation { id: scanned, first_scan_done: true },
		KnownInstallation { id: new, first_scan_done: false },
	];
	assert_eq!(view(&db).known_installations(), expected);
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
	let stored =
		|id| block_on(db.read(move |conn| read_peer_secret(conn, &claim(id), &account))).unwrap();
	store(1);
	assert_eq!(stored(2), None, "the second claim has no key yet");
	store(2);
	block_on(db.write(move |tx| delete_peer_secrets(tx, &[(claim(1), account)]))).unwrap();
	assert_eq!(stored(1), None);
	assert_eq!(stored(2), Some(coin.secret().clone()));
}

mod observations;
mod purses;
mod restart;
mod stored_policy;
