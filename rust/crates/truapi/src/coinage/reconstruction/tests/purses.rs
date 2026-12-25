//! Whose purse holds what a scan finds.

use super::*;

const PRODUCT: &[u8] = b"product";

/// The empty tag is the one of a purse that no product owns.
#[test]
fn a_recovered_purse_keeps_its_id_and_its_coins() {
	let bench = Bench::listing(&[EARLIER]);
	let coin = earlier_coin(PurseId(1), 2);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	let recovered = PurseRecord {
		id: PurseId(1),
		name: "Recovered purse 1".to_owned(),
		created: NOW,
		tag: Vec::new(),
		state: PurseState::Open,
	};
	assert_eq!(bench.wallet.view().purse(PurseId(1)), Some(&recovered));
	assert_eq!(bench.assets(PurseId(1)), [coin]);
	assert_eq!(bench.assets(PurseId::MAIN), []);
}

/// The first scan did not reach the old purse, because too many empty ones lie before it.
/// A product then got its identifier, and must not see the money of the old owner.
#[test]
fn a_reused_purse_id_shows_no_old_value() {
	let bench = Bench::listing(&[EARLIER]);
	let created = bench
		.wallet
		.db
		.write(|tx| create_purse(tx, "tickets".to_owned(), PRODUCT.to_vec(), 0));
	let reused = block_on(created).unwrap();
	let coin = earlier_coin(reused, 2);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(reused), []);
	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

#[test]
fn a_product_keeps_the_purse_its_backup_names() {
	let bench = Bench::over(wallet_from_backup(|_, _| Ok(())), &[EARLIER]);
	let coin = earlier_coin(PurseId(0), 2);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.wallet.view().purse(PurseId(0)).unwrap().tag, PRODUCT);
	assert_eq!(bench.assets(PurseId(0)), [coin]);
}

/// A closed purse is not shown anywhere, so its value would be lost to the user.
#[test]
fn value_found_in_a_closed_purse_counts_in_the_purse_it_was_drained_into() {
	let wallet = wallet_from_backup(|tx, purse| {
		let target = create_purse(tx, "target".to_owned(), Vec::new(), 0)?;
		begin_delete(tx, purse, target)?.expect("both purses are open");
		close_purse(tx, purse)
	});
	let bench = Bench::over(wallet, &[EARLIER]);
	let coin = earlier_coin(PurseId(0), 2);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(PurseId(0)), []);
	assert_eq!(bench.assets(PurseId(1)), [coin]);
}

/// The walk ends after two empty purses. A purse that the backup names is read however many
/// empty ones lie before it.
#[test]
fn a_purse_the_backup_names_is_scanned_behind_empty_ones() {
	let wallet = wallet_from_backup(|tx, _| {
		for name in ["second", "third", "fourth"] {
			create_purse(tx, name.to_owned(), Vec::new(), 0)?;
		}
		Ok(())
	});
	let bench = Bench::over(wallet, &[EARLIER]);
	let coin = earlier_coin(PurseId(3), 0);
	bench.put_coin(coin);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(PurseId(3)), [coin]);
}

/// The user starts a deep search for money that the first scan missed. A walk over unknown
/// purses would take minutes for each installation.
#[test]
fn a_deep_search_covers_the_known_purses_and_no_other() {
	let bench = Bench::over(wallet_from_backup(|_, _| Ok(())), &[EARLIER]);
	let coins = [PurseId::MAIN, PurseId(0), PurseId(1)].map(|purse| earlier_coin(purse, 5));
	coins.into_iter().for_each(|coin| bench.put_coin(coin));

	let deep_search = ReconstructionScope { purses: Purses::Known, depth: ScanDepth::Deep };
	bench.reconstruct(&deep_search).unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [coins[0]]);
	assert_eq!(bench.assets(PurseId(0)), [coins[1]]);
	assert_eq!(bench.assets(PurseId(1)), []);
}

/// A new wallet that restores the purse backup of an old one. The old wallet has the
/// purse 0 of a product, and `change` ran on it before the backup.
fn wallet_from_backup(
	change: impl FnOnce(&rusqlite::Transaction<'_>, PurseId) -> Result<(), DbError> + Send + 'static,
) -> TestWallet {
	let old = started_store(PrivacyPolicy::fastest());
	let changed = old.write(move |tx| {
		let purse = create_purse(tx, "tickets".to_owned(), PRODUCT.to_vec(), 0)?;
		change(tx, purse)
	});
	block_on(changed).unwrap();
	let backup = block_on(old.read(purse_backup)).unwrap();

	let db = open_memory_core_db();
	let started = db.write(move |tx| {
		load_or_create_installation(tx, INSTALLATION, 0)?;
		initialize_on_first_start(tx, &PrivacyPolicy::fastest(), Some(&backup), 0)
	});
	block_on(started).unwrap().unwrap();
	TestWallet { db }
}

/// All installations number their purses in the same sequence. Counted for one alone, the
/// first two purses would end the walk before the last one.
#[test]
fn a_purse_is_empty_only_under_every_installation() {
	let bench = Bench::listing(&[EARLIER, OTHER]);
	bench.put_coin(Asset::Coin { purse: PurseId(1), installation: OTHER, index: 0 });
	let last = earlier_coin(PurseId(3), 0);
	bench.put_coin(last);

	bench.reconstruct(&ReconstructionScope::FIRST_SCAN).unwrap();

	assert_eq!(bench.assets(PurseId(3)), [last]);
}
