use super::*;
use crate::{
	coinage::{
		PrivacyPolicy, PrivacyPreset, PrivacyThresholds,
		ledger::{CoinRead, EntryOnChain, EntryRead},
		operation::OpKey,
		registration::{Admission, RecordAssets},
		testing::{
			chain_params, entry_in_ring, hold_coin, hold_entry, mint, observe_coin, observe_entry,
			present_coin, register_rows, register_with_status, set_status, store_with_policy,
			unbuilt_engine, unused_quota, view,
		},
		tokens::UnloadQuota,
	},
	store::Db,
};

const NOW: u64 = 1_000_000;

fn wallet() -> Db {
	store_with_policy(PrivacyPolicy::fastest())
}

fn balance_with(db: &Db, quota: &UnloadQuota) -> Balance {
	let (view, params) = (view(db), chain_params());
	let facts = WalletFacts { view: &view, quota: Some(quota), now: NOW, params: &params };
	balance(facts, PurseId::MAIN)
}

fn balance_of_main(db: &Db) -> Balance {
	balance_with(db, &unused_quota(20))
}

fn holdings_of_main(db: &Db) -> Holdings {
	let (view, params, quota) = (view(db), chain_params(), unused_quota(20));
	let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
	holdings(facts, PurseId::MAIN)
}

#[test]
fn every_holding_falls_in_exactly_one_bucket() {
	let db = store_with_policy(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_entry(&db, 4, EntryRead::Included(entry_in_ring(0)), NOW - 100);
	hold_coin(&db, 3, present_coin(3, 0, None), NOW - 100);
	hold_coin(&db, 2, present_coin(2, 0, Some(NOW + 60)), NOW - 100);
	hold_coin(&db, 1, present_coin(1, 14, None), NOW - 100);
	let expected = Balance { spendable: 8, held_back: 16, arriving: 4 + 2 };
	assert_eq!(balance_of_main(&db), expected);
}

/// The day's free tokens can be used up while the money is still there. A card
/// that then showed less would tell the user that money is gone, so the payment
/// that needs a token is refused instead.
#[test]
fn a_ready_entry_counts_as_spendable_without_a_free_token() {
	let db = wallet();
	hold_entry(&db, 4, EntryRead::Included(entry_in_ring(0)), NOW - 100);
	let spendable = Balance { spendable: 16, ..Balance::default() };
	assert_eq!(balance_with(&db, &unused_quota(0)), spendable);
}

/// The same seed runs on two devices, and the other one spent the coin. No
/// record here says so. As soon as the coin's own creation is final, its
/// absence can only mean that it is spent.
#[test]
fn a_coin_another_device_spent_leaves_the_balance() {
	let db = wallet();
	let change = hold_coin(&db, 3, present_coin(3, 0, None), NOW - 100);
	let split = register_with_status(&db, 1, mint(change), "PENDING_SUCCESS", None);
	observe_coin(&db, change, CoinRead::Absent, NOW - 100);
	let arriving = Balance { arriving: 8, ..Balance::default() };
	assert_eq!(balance_of_main(&db), arriving, "a reorganisation can have dropped the split");

	set_status(&db, split, "FINALIZED_SUCCESS", None);
	assert_eq!(balance_of_main(&db), Balance::default());

	observe_coin(&db, change, present_coin(3, 0, None), NOW - 100);
	let spendable = Balance { spendable: 8, ..Balance::default() };
	assert_eq!(balance_of_main(&db), spendable, "a reorganisation brings the coin back");
}

#[test]
fn an_entry_unloaded_elsewhere_counts_nowhere() {
	let db = wallet();
	let unloaded = hold_entry(&db, 4, EntryRead::Included(entry_in_ring(0)), NOW - 100);
	assert_eq!(balance_of_main(&db).spendable, 16);
	observe_entry(&db, unloaded, EntryRead::Unloaded(entry_in_ring(0)), NOW - 100);
	assert_eq!(balance_of_main(&db), Balance::default());
}

/// A crash of the old app could leave a coin in its tables that no transaction
/// creates and that never reached the chain. The import copies the row as it
/// is.
#[test]
fn an_imported_coin_that_is_not_on_chain_counts_nowhere() {
	let db = wallet();
	hold_coin(&db, 3, CoinRead::Absent, NOW - 100);
	hold_entry(&db, 4, EntryRead::Absent, NOW - 100);
	assert_eq!(balance_of_main(&db), Balance::default());
}

/// The score both shipped wallets draw for a ring.
#[test]
fn fungibility_is_the_share_of_a_ring_that_unloads_have_not_spent() {
	let score = |included, unloaded| fungibility(RingOccupancy { size: 10, included, unloaded });
	assert_eq!(score(10, Some(0)), Some(100));
	assert_eq!(score(10, Some(5)), Some(75));
	assert_eq!(score(5, Some(0)), Some(50));
	assert_eq!(score(5, Some(9)), Some(0));
	assert_eq!(score(0, Some(0)), Some(0));
	assert_eq!(score(10, None), None);
}

/// The score of a ring that includes 10 members of which 5 are unloaded.
fn half_unloaded_score() -> Option<u8> {
	let size = chain_params().ring_size();
	fungibility(RingOccupancy { size, included: 10, unloaded: Some(5) })
}

fn entry_unloaded(ring: u32, unloaded: Option<u32>) -> EntryRead {
	EntryRead::Included(EntryOnChain { unloaded, ..entry_in_ring(ring) })
}

/// A wallet card draws a row per counted coin and entry next to the balance,
/// so both come from one snapshot, and a coin this wallet unloaded carries
/// the ring it left.
#[test]
fn holdings_carry_a_row_per_counted_holding_with_what_the_card_draws() {
	let db = wallet();
	let spare = hold_coin(&db, 3, present_coin(3, 2, None), NOW - 100);
	let locked = hold_coin(&db, 2, present_coin(2, 0, Some(NOW + 60)), NOW - 100);
	let unknown = hold_entry(&db, 4, entry_unloaded(1, None), NOW - 100);
	let left = hold_entry(&db, 5, entry_unloaded(0, Some(5)), NOW - 100);
	let unloaded = hold_coin(&db, 5, present_coin(5, 1, None), NOW - 100);
	let engine = unbuilt_engine(db.clone());
	let rows = RecordAssets { inputs: vec![left], outputs: vec![unloaded] };
	let unload =
		register_rows(&engine, &OpKey::own([1; 32]), Admission::Ordinary, vec![rows]).unwrap()[0];
	set_status(&db, unload, "FINALIZED_SUCCESS", None);

	let row = |asset, exponent, ready, age, batch_unloaded, fungibility| Holding {
		asset,
		exponent: Exponent::new(exponent).unwrap(),
		ready,
		age,
		batch_unloaded,
		fungibility,
	};
	assert_eq!(
		holdings_of_main(&db),
		Holdings {
			balance: balance_of_main(&db),
			rows: vec![
				row(spare, 3, true, Some(2), false, None),
				row(locked, 2, false, Some(0), false, None),
				row(unloaded, 5, true, Some(1), true, half_unloaded_score()),
				row(unknown, 4, true, None, false, None),
			],
		}
	);
}

mod use_cases;
