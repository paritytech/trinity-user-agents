//! What the ledger keeps of the other installations of the seed.

use super::*;
use crate::gap_scan::{IndexSpaceProgress, ScanPosition};

const OTHER: InstallationId = InstallationId([1; 32]);

fn progress(db: &Db, installation: InstallationId, purse: PurseId) -> IndexSpaceProgress {
	block_on(db.read(move |conn| read_scan_progress(conn, installation, purse))).unwrap()
}

/// The registry lists the current installation too, whose assets the ledger knows. The list is
/// read again on each start, so adding an installation twice must not make recovery scan it
/// again.
#[test]
fn the_other_installations_are_added_once() {
	let db = ledger();
	let new = InstallationId([2; 32]);
	block_on(db.write(move |tx| {
		add_installations(tx, &[INSTALLATION, new, OTHER])?;
		finish_scans(tx, &[OTHER])?;
		add_installations(tx, &[OTHER, new])
	}))
	.unwrap();

	let stored = view(&db);
	let expected = [
		KnownInstallation { id: OTHER, first_scan_done: true },
		KnownInstallation { id: new, first_scan_done: false },
	];
	assert_eq!(stored.known_installations(), expected);
	assert_eq!(stored.unscanned_installations(), [new]);
	assert_eq!(stored.current_installation(), Some(INSTALLATION));
}

/// The app can be closed in the middle of a scan. The next one goes on in the same purse, and
/// needs to know how long the empty run is and whether the purse held anything.
#[test]
fn the_position_of_a_scan_is_kept_for_each_purse_and_installation() {
	let db = ledger();
	let another = InstallationId([2; 32]);
	let position = ScanPosition { next_index: 500, empty_run: 20, held_anything: true };
	let later = ScanPosition { next_index: 1_000, ..position };
	block_on(db.write(move |tx| {
		add_installations(tx, &[OTHER, another])?;
		save_scan_position(tx, OTHER, PurseId(3), position)?;
		save_scan_position(tx, OTHER, PurseId::MAIN, position)?;
		save_scan_position(tx, OTHER, PurseId::MAIN, later)
	}))
	.unwrap();

	let at = |position| IndexSpaceProgress { position, finished_scans_end: 0 };
	assert_eq!(progress(&db, OTHER, PurseId(3)), at(position));
	assert_eq!(progress(&db, OTHER, PurseId::MAIN), at(later));
	assert_eq!(progress(&db, another, PurseId(3)), IndexSpaceProgress::default());
}

/// A coin can land at a key that a finished scan has read as empty, so the next one reads from
/// the start. The deep search has to know how far the scans have been. An interrupted scan of
/// another installation is not touched.
#[test]
fn a_finished_scan_is_remembered_and_the_next_one_starts_at_the_first_key() {
	let db = ledger();
	let interrupted = InstallationId([2; 32]);
	let end = ScanPosition { next_index: 2_500, empty_run: 2_100, held_anything: true };
	let shorter = ScanPosition { next_index: 1_000, ..end };
	block_on(db.write(move |tx| {
		add_installations(tx, &[OTHER, interrupted])?;
		save_scan_position(tx, OTHER, PurseId::MAIN, end)?;
		save_scan_position(tx, interrupted, PurseId::MAIN, end)?;
		finish_scans(tx, &[OTHER])?;
		save_scan_position(tx, OTHER, PurseId::MAIN, shorter)?;
		finish_scans(tx, &[OTHER])
	}))
	.unwrap();

	let start = ScanPosition::default();
	let finished = IndexSpaceProgress { position: start, finished_scans_end: 2_500 };
	assert_eq!(progress(&db, OTHER, PurseId::MAIN), finished);
	let open = IndexSpaceProgress { position: end, finished_scans_end: 0 };
	assert_eq!(progress(&db, interrupted, PurseId::MAIN), open);
}
