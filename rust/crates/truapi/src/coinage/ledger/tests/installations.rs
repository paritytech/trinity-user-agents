//! What the ledger keeps of the earlier installations.

use super::*;
use crate::gap_scan::ScanPosition;

/// The purse of a found asset comes back with it. The registry also lists the current
/// installation, which no scan covers, because the ledger knows its assets.
#[test]
fn a_found_asset_brings_its_purse_back() {
	let db = ledger();
	let earlier = InstallationId([1; 32]);
	let found = AssetRecord {
		asset: Asset::Entry { purse: PurseId(3), installation: earlier, index: 5 },
		exponent: exponent(2),
	};
	block_on(db.write(move |tx| {
		add_installations(tx, &[INSTALLATION, earlier])?;
		record_found_assets(
			tx,
			block(1),
			&[(found, ReadOutcome::Entry(EntryRead::Onboarding))],
			0,
			PAGE_SIZE,
		)
	}))
	.unwrap();
	let current =
		block_on(db.write(|tx| allocate(tx, PurseId(3), AssetKind::Coin, &[exponent(0)]))).unwrap()
			[0];
	let snapshot = view(&db);
	let assets = |purse| snapshot.assets(purse).map(|record| record.asset).collect::<Vec<_>>();
	assert_eq!(assets(PurseId::MAIN), []);
	assert_eq!(assets(PurseId(3)), [current, found.asset]);
	assert_eq!(snapshot.purse(PurseId(3)).unwrap().name, "Recovered purse 3");
	let known: Vec<_> = snapshot.installations().iter().map(|(id, _)| *id).collect();
	assert_eq!(known, [earlier]);
	assert_eq!(snapshot.current_installation(), Some(INSTALLATION));
}

/// A scan goes on after a restart where it stopped. The list of installations is
/// read again on each start, so learning one twice must not lose its progress.
#[test]
fn each_installation_keeps_the_progress_of_its_own_scan() {
	let db = ledger();
	let (scanned, new) = (InstallationId([1; 32]), InstallationId([2; 32]));
	let position = ScanPosition { next_index: 500, empty_run: 20, held_anything: true };
	block_on(db.write(move |tx| {
		add_installations(tx, &[scanned, new])?;
		save_scan_position(tx, scanned, PurseId(3), position)?;
		mark_first_scan_done(tx, scanned)?;
		add_installations(tx, &[scanned, new])
	}))
	.unwrap();

	let positions = [(PurseId(3), position)].into();
	let progress = ScanProgress { first_scan_done: true, positions };
	let expected = [(scanned, progress), (new, ScanProgress::default())];
	assert_eq!(view(&db).installations(), expected);
}
