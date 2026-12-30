//! Whose purse holds what a scan finds.

use super::*;

/// The empty tag is the one of a purse that no product owns.
#[test]
fn a_recovered_purse_keeps_its_id_and_its_coins() {
	let bench = Bench::listing(&[EARLIER]);
	let coin = earlier_coin(PurseId(1), 2);
	bench.put_coin(coin);

	bench.start().unwrap();

	let recovered = PurseRecord {
		id: PurseId(1),
		name: "Recovered purse 1".to_owned(),
		created: NOW,
		tag: Vec::new(),
		state: PurseState::Open,
		origin: PurseOrigin::Recovered,
	};
	assert_eq!(bench.wallet.view().purse(PurseId(1)), Some(&recovered));
	assert_eq!(bench.assets(PurseId(1)), [coin]);
	assert_eq!(bench.assets(PurseId::MAIN), []);
}

/// A new purse derives its keys under the current installation, but its owner would see the
/// money of the old one with the same identifier.
#[test]
fn a_purse_that_is_created_after_a_scan_gets_an_identifier_above_the_recovered_ones() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId(1), 0));
	bench.start().unwrap();

	assert_eq!(bench.create_purse("tickets"), PurseId(2));
}

/// The first scan did not reach the old purse, because too many empty ones lie before it.
/// A product then got its identifier, and must not see the money of the old owner.
#[test]
fn a_reused_purse_id_shows_no_old_value() {
	let bench = Bench::listing(&[EARLIER]);
	let reused = bench.create_purse("tickets");
	let coin = earlier_coin(reused, 2);
	bench.put_coin(coin);

	bench.start().unwrap();

	assert_eq!(bench.assets(reused), []);
	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

/// A closed purse is not shown anywhere, so its value would be lost to the user.
#[test]
fn value_found_in_a_closed_purse_counts_in_the_purse_it_was_drained_into() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId(0), 0));
	bench.start().unwrap();
	let target = bench.create_purse("target");
	let close_recovered_purse = move |tx: &rusqlite::Transaction<'_>| {
		begin_delete(tx, PurseId(0), target).expect("both purses are open");
		close_purse(tx, PurseId(0))
	};
	block_on(bench.wallet.db.write(close_recovered_purse)).unwrap();
	let late_coin = earlier_coin(PurseId(0), 5);
	bench.put_coin(late_coin);

	bench.search_deeper().unwrap();

	assert_eq!(bench.assets(PurseId(0)), []);
	assert_eq!(bench.assets(target), [earlier_coin(PurseId(0), 0), late_coin]);
}

/// The search for unknown purses ends after two empty ones. A purse that the store knows is
/// read however many empty ones lie before it.
#[test]
fn a_purse_that_the_store_knows_is_scanned_behind_empty_ones() {
	let bench = Bench::listing(&[EARLIER]);
	for name in ["first", "second", "third", "fourth"] {
		bench.create_purse(name);
	}
	let coin = earlier_coin(PurseId(3), 0);
	bench.put_coin(coin);

	bench.start().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [coin]);
}

/// The user starts a deep search for money that the first scan missed. A search for unknown
/// purses would take minutes for each installation.
#[test]
fn a_deep_search_covers_the_known_purses_and_no_other() {
	let bench = Bench::listing(&[EARLIER]);
	bench.put_coin(earlier_coin(PurseId(0), 0));
	bench.start().unwrap();
	let [in_main, in_known, in_unknown] =
		[PurseId::MAIN, PurseId(0), PurseId(1)].map(|purse| earlier_coin(purse, 6));
	[in_main, in_known, in_unknown]
		.into_iter()
		.for_each(|coin| bench.put_coin(coin));

	bench.search_deeper().unwrap();

	assert_eq!(bench.assets(PurseId::MAIN), [in_main]);
	assert_eq!(bench.assets(PurseId(0)), [earlier_coin(PurseId(0), 0), in_known]);
	assert_eq!(bench.wallet.view().purse(PurseId(1)), None);
}

/// All installations number their purses in the same sequence. Counted for one alone, the
/// first two purses would end the search before the last one.
#[test]
fn a_purse_is_empty_only_under_every_installation() {
	let bench = Bench::listing(&[EARLIER, OTHER]);
	bench.put_coin(Asset::Coin { purse: PurseId(1), installation: OTHER, index: 0 });
	let last = earlier_coin(PurseId(3), 0);
	bench.put_coin(last);

	bench.start().unwrap();

	assert_eq!(bench.assets(PurseId(3)), [last]);
}
