use futures::executor::block_on;
use subxt::utils::H256;

use super::*;
use crate::{
	chain::HashAndNumber,
	coinage::{
		Exponent, PolicyValues, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, PurseId,
		RecycleAge,
		ledger::{
			AssetKind, CoinRead, EntryOnChain, EntryRead, FoundAssets, allocate, commit_marks,
			create_purse, mark_disclosed, record_final_claims, record_found_assets,
		},
		operation::{OpKind, begin},
		registration::{Admission, RecordAssets},
		testing::{
			allocate_asset, chain_params, entry_in_ring, hold_coin, mint, observe_coin,
			observe_entry, observe_failed_coin_read, present_coin, quota_with_used, register_rows,
			set_status, spend, store_with_policy, unbuilt_engine, unused_quota, view,
		},
	},
	durable::DurableTxId,
	installation::InstallationId,
	runtime::personhood::PersonhoodCollection,
	store::Db,
};

const NOW: u64 = 1_000_000;
const DAY: u64 = 86_400;

struct Wallet {
	db: Db,
	operations: u8,
}

impl Wallet {
	fn new(policy: PrivacyPolicy) -> Self {
		Self { db: store_with_policy(policy), operations: 0 }
	}

	fn allocate(&self, kind: AssetKind, exponent: u8) -> Asset {
		allocate_asset(&self.db, kind, exponent)
	}

	fn observe_coin(&self, coin: Asset, read: CoinRead) {
		observe_coin(&self.db, coin, read, NOW);
	}

	fn observe_entry(&self, entry: Asset, read: EntryRead, now: u64) {
		observe_entry(&self.db, entry, read, now);
	}

	fn coin(&self, exponent: u8, age: u32) -> Asset {
		hold_coin(&self.db, exponent, present_coin(exponent, age, None), NOW)
	}

	fn register(
		&mut self,
		rows: RecordAssets,
		status: &'static str,
		failure: Option<&'static str>,
	) -> DurableTxId {
		self.operations += 1;
		let operation = OpKey { scope: b"p".to_vec(), id: [self.operations; 32] };
		let engine = unbuilt_engine(self.db.clone());
		let record =
			register_rows(&engine, &operation, Admission::Ordinary, vec![rows]).unwrap()[0];
		set_status(&self.db, record, status, failure);
		record
	}

	fn create_purse(&self) -> PurseId {
		let purse = self.db.write(|tx| create_purse(tx, "product".into(), Vec::new(), 0));
		block_on(purse).unwrap()
	}

	fn disclose(&self, coin: Asset) {
		block_on(self.db.write_interactive(move |tx| mark_disclosed(tx, &[coin]))).unwrap();
	}

	fn state(&self, asset: &Asset) -> AssetState {
		self.state_at(asset, NOW)
	}

	fn state_at(&self, asset: &Asset, now: u64) -> AssetState {
		self.state_with(asset, now, Some(&unused_quota(20)))
	}

	fn state_with(&self, asset: &Asset, now: u64, quota: Option<&UnloadQuota>) -> AssetState {
		let (view, params) = (view(&self.db), chain_params());
		let facts = WalletFacts { view: &view, quota, now, params: &params };
		let mut assets = classify_purse(facts, PurseId::MAIN).into_iter();
		assets.find(|classified| classified.record.asset == *asset).unwrap().state
	}

	fn export_status(&self, coin: &Asset) -> Option<ExportStatus> {
		export_status(coin, &view(&self.db))
	}

	fn due_coins(&self, purse: PurseId) -> Vec<Asset> {
		let (view, params, quota) = (view(&self.db), chain_params(), unused_quota(20));
		let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
		coins_due_for_recycling(facts, purse)
	}
}

/// A policy that recycles a coin from age 2, while at most a fifth of the purse is
/// unavailable.
fn recycling_policy() -> PrivacyPolicy {
	let values = PolicyValues {
		recycle_at: RecycleAge::Age(2),
		max_unavailable_share: 20,
		..PrivacyPolicy::fastest().values().clone()
	};
	PrivacyPolicy::new(values).expect("a legal policy")
}

fn balanced() -> PrivacyPolicy {
	PrivacyPreset::Balanced.policy(&PrivacyThresholds::default())
}

fn in_ring(included: u32, members: u32, closed: bool, expires_at: Option<u64>) -> EntryRead {
	EntryRead::Included(EntryOnChain {
		ring: 0,
		revision: 1,
		page: 0,
		position: 0,
		members,
		included,
		closed,
		expires_at,
		locked_until: None,
		unloaded: None,
	})
}

/// `read` of an entry in a ring where `count` members are unloaded.
fn with_unloaded(read: EntryRead, count: u32) -> EntryRead {
	match read {
		EntryRead::Included(entry) => {
			EntryRead::Included(EntryOnChain { unloaded: Some(count), ..entry })
		},
		other => other,
	}
}

#[test]
fn a_coin_has_the_first_class_that_fits() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let available = wallet.coin(2, 0);
	assert_eq!(wallet.state(&available).class, AssetClass::Coin(CoinClass::Available));

	let held = wallet.coin(2, 0);
	wallet.register(spend(held), "PENDING", None);
	assert!(matches!(wallet.state(&held).class, AssetClass::Coin(CoinClass::InUse(_))));

	let spent = wallet.coin(2, 0);
	wallet.register(spend(spent), "FINALIZED_SUCCESS", None);
	assert_eq!(wallet.state(&spent).class, AssetClass::Coin(CoinClass::Spent));

	let freed = wallet.coin(2, 0);
	wallet.register(spend(freed), "FAILURE", Some("REJECTED"));
	assert_eq!(
		wallet.state(&freed).class,
		AssetClass::Coin(CoinClass::Available),
		"a failed consumer frees it"
	);

	let minting = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(minting), "PENDING_SUCCESS", None);
	assert_eq!(
		wallet.state(&minting).class,
		AssetClass::Coin(CoinClass::Minting),
		"best-chain success settles nothing"
	);

	let received = wallet.coin(1, 0);
	wallet.register(mint(received), "PENDING_SUCCESS", None);
	assert_eq!(wallet.state(&received).class, AssetClass::Coin(CoinClass::Available));

	let void = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(void), "FAILURE", Some("EXPIRED"));
	assert_eq!(wallet.state(&void).class, AssetClass::Coin(CoinClass::Void));

	let exported = wallet.coin(3, 0);
	wallet.disclose(exported);
	let state = wallet.state(&exported);
	assert_eq!(state.class, AssetClass::Coin(CoinClass::Exported));
	assert_eq!(state.selectability, Selectability::Never);
	assert_eq!(wallet.export_status(&exported), Some(ExportStatus::AwaitingPayee));
}

#[test]
fn a_coin_is_arriving_before_it_is_held_back() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let unseen = wallet.allocate(AssetKind::Coin, 0);
	assert_eq!(
		wallet.state(&unseen).selectability,
		Selectability::Arriving(Arriving::NeverObserved)
	);

	let locked = wallet.allocate(AssetKind::Coin, 0);
	wallet.observe_coin(locked, present_coin(0, 0, Some(NOW + 1)));
	assert_eq!(wallet.state(&locked).selectability, Selectability::Arriving(Arriving::Locked));
	let unlocked = wallet.allocate(AssetKind::Coin, 0);
	wallet.observe_coin(unlocked, present_coin(0, 0, Some(NOW)));
	assert_eq!(wallet.state(&unlocked).selectability, Selectability::Now);

	let old = wallet.coin(0, 14);
	assert_eq!(wallet.state(&old).selectability, Selectability::Arriving(Arriving::AgeCutoff));
	let young = wallet.coin(0, 13);
	assert_eq!(
		wallet.state(&young).selectability,
		Selectability::Now,
		"fastest recycles only at the cutoff"
	);
}

#[test]
fn recycling_admits_the_oldest_coins_while_the_share_allows() {
	let wallet = Wallet::new(recycling_policy());
	let young = wallet.coin(3, 1);
	let oldest = wallet.coin(1, 9);
	let older = wallet.coin(1, 5);
	let old = wallet.coin(1, 3);
	// Total 14 cents; the cap is 2.8: the first coin takes the unavailable value to 2, the second
	// to 4.
	assert_eq!(wallet.due_coins(PurseId::MAIN), [oldest, older]);
	assert_eq!(wallet.state(&oldest).selectability, Selectability::HeldBack(HeldBack::RecycleDue));
	assert_eq!(
		wallet.state(&old).selectability,
		Selectability::Now,
		"the cap holds it back from recycling"
	);
	assert_eq!(wallet.state(&young).selectability, Selectability::Now);
}

/// With few tokens left, more vouchers would only wait for a token. An unknown quota
/// is not a low one.
#[test]
fn a_low_quota_stops_recycling_and_an_unknown_one_does_not() {
	let wallet = Wallet::new(recycling_policy());
	let old = wallet.coin(1, 9);
	let four_free = quota_with_used(PersonhoodCollection::People, 20, 4..20);
	let with_quota = |quota| wallet.state_with(&old, NOW, quota).selectability;
	assert_eq!(with_quota(Some(&four_free)), Selectability::Now);
	assert_eq!(with_quota(None), Selectability::HeldBack(HeldBack::RecycleDue));
}

#[test]
fn of_two_coins_of_one_age_the_lower_index_is_recycled_first() {
	let wallet = Wallet::new(recycling_policy());
	let first = wallet.coin(1, 5);
	wallet.coin(1, 5);
	wallet.coin(2, 0);
	assert_eq!(wallet.due_coins(PurseId::MAIN), [first]);
}

/// The money of an earlier recycling is still on its way into a ring. If it did not
/// count, the sweep would lock away the next share of the purse at each block.
#[test]
fn an_entry_that_is_not_ready_uses_up_the_recycling_budget() {
	let wallet = Wallet::new(recycling_policy());
	wallet.coin(1, 9);
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe_entry(entry, EntryRead::Onboarding, NOW);
	assert_eq!(wallet.due_coins(PurseId::MAIN), []);
}

/// Another policy would not make the coin spendable, so it does not show as held back.
#[test]
fn a_locked_coin_that_is_due_for_recycling_is_arriving() {
	let wallet = Wallet::new(recycling_policy());
	let coin = wallet.allocate(AssetKind::Coin, 1);
	wallet.observe_coin(coin, present_coin(1, 9, Some(NOW + 1)));
	assert_eq!(wallet.due_coins(PurseId::MAIN), [coin]);
	assert_eq!(wallet.state(&coin).selectability, Selectability::Arriving(Arriving::Locked));
}

/// The purse of a product recycles its own coins, whatever the main purse holds.
#[test]
fn each_purse_recycles_by_its_own_value() {
	let wallet = Wallet::new(recycling_policy());
	let in_main = wallet.coin(1, 9);
	let purse = wallet.create_purse();
	let exponent = Exponent::new(1);
	let allocated = wallet.db.write(move |tx| allocate(tx, purse, AssetKind::Coin, &[exponent]));
	let in_product_purse = block_on(allocated).unwrap()[0];
	wallet.observe_coin(in_product_purse, present_coin(1, 5, None));
	assert_eq!(wallet.due_coins(PurseId::MAIN), [in_main]);
	assert_eq!(wallet.due_coins(purse), [in_product_purse]);
}

/// Value of a product purse from before a reinstall counts in the main purse. If
/// the coin were judged by its old purse, the balance would show it as
/// spendable while the sweep takes it.
#[test]
fn a_recovered_coin_is_judged_by_the_purse_that_holds_it() {
	let wallet = Wallet::new(balanced());
	let purse = wallet.create_purse();
	let recovered = Asset::Coin { purse, installation: InstallationId([1; 32]), index: 0 };
	let CoinRead::Present(coin) = present_coin(3, 5, None) else { unreachable!() };
	let found = FoundAssets {
		at: HashAndNumber { number: 1, hash: H256::repeat_byte(1) },
		coins: vec![(recovered, coin)],
		entries: Vec::new(),
	};
	block_on(wallet.db.write(move |tx| record_found_assets(tx, &found, NOW, 255))).unwrap();

	let selectability = wallet.state(&recovered).selectability;

	assert_eq!(selectability, Selectability::HeldBack(HeldBack::RecycleDue));
}

#[test]
fn an_entry_walks_from_arriving_through_held_back_to_ready() {
	let wallet = Wallet::new(balanced());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	// The key is first seen included at NOW.
	let at = |read: EntryRead, now: u64| {
		wallet.observe_entry(entry, read, NOW);
		wallet.state_at(&entry, now).selectability
	};
	assert_eq!(
		wallet.state(&entry).selectability,
		Selectability::Arriving(Arriving::NeverObserved)
	);
	assert_eq!(at(EntryRead::Onboarding, NOW), Selectability::Arriving(Arriving::Minting));
	assert_eq!(at(in_ring(0, 1, false, None), NOW), Selectability::Arriving(Arriving::NotIncluded));
	let later = NOW + 61;
	assert_eq!(
		at(in_ring(10, 10, false, None), later),
		Selectability::HeldBack(HeldBack::RingBelowThreshold)
	);
	let eight_unclaimed = || with_unloaded(in_ring(40, 40, false, None), 32);
	assert_eq!(at(eight_unclaimed(), NOW + 599), Selectability::HeldBack(HeldBack::MinimumWait));
	assert_eq!(at(eight_unclaimed(), NOW + 600), Selectability::Now, "ten minutes among eight");
	assert_eq!(
		at(in_ring(154, 154, false, None), later),
		Selectability::Now,
		"20 percent of 767 members"
	);
	let state = wallet.state_at(&entry, later);
	assert_eq!(state.class, AssetClass::Entry(EntryClass::Available));
}

#[test]
fn an_entry_near_expiry_is_left_to_the_rescue_and_an_expired_one_is_gone() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe_entry(entry, in_ring(5, 5, true, Some(NOW + DAY)), NOW - 10);
	assert_eq!(wallet.state(&entry).selectability, Selectability::Arriving(Arriving::RescueMargin));
	wallet.observe_entry(entry, in_ring(5, 5, true, Some(NOW + 30 * DAY)), NOW);
	assert_eq!(wallet.state(&entry).selectability, Selectability::Now);
	wallet.observe_entry(entry, EntryRead::Absent, NOW);
	let state = wallet.state(&entry);
	assert_eq!(state.class, AssetClass::Entry(EntryClass::Expired));
	assert_eq!(state.selectability, Selectability::Never);
}

#[test]
fn an_entry_inside_a_chain_lock_is_arriving() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	let locked = EntryOnChain { locked_until: Some(NOW + 1), ..entry_in_ring(0) };
	wallet.observe_entry(entry, EntryRead::Included(locked), NOW - 10);
	assert_eq!(wallet.state(&entry).selectability, Selectability::Arriving(Arriving::Locked));
}

/// The verdict on the creating transaction can come before the first read of the
/// block that holds the coin. The coin is on its way then, and not gone.
#[test]
fn a_coin_that_no_block_has_shown_is_still_arriving() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(coin), "FINALIZED_SUCCESS", None);
	wallet.observe_coin(coin, CoinRead::Absent);
	let state = wallet.state(&coin);
	assert_eq!(state.class, AssetClass::Coin(CoinClass::Minting));
	assert_eq!(state.selectability, Selectability::Arriving(Arriving::Minting));
}

/// The account holds a coin that this layer cannot spend, so the balance must not
/// promise it.
#[test]
fn a_coin_of_another_instance_counts_nowhere() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(1, 0);
	wallet.observe_coin(coin, CoinRead::OtherInstance);
	let state = wallet.state(&coin);
	assert_eq!(state.class, AssetClass::Coin(CoinClass::Gone));
	assert_eq!(state.selectability, Selectability::Never);
}

/// The connection drops for a moment. The user's money must not leave the balance or
/// become unusable because of it.
#[test]
fn a_coin_stays_spendable_after_a_failed_read() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(1, 0);
	observe_failed_coin_read(&wallet.db, coin, NOW);
	let state = wallet.state(&coin);
	assert_eq!(state.class, AssetClass::Coin(CoinClass::Available));
	assert_eq!(state.selectability, Selectability::Now);
}

/// Without the first sight, the voucher would stay in the arriving balance for
/// good. Its ring is cleaned up, but no block ever showed it included.
#[test]
fn an_entry_whose_ring_was_cleaned_up_counts_nowhere() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	let load = wallet.register(mint(entry), "PENDING_SUCCESS", None);
	wallet.observe_entry(entry, EntryRead::Onboarding, NOW);
	wallet.observe_entry(entry, EntryRead::Absent, NOW);
	let reorganised = wallet.state(&entry).selectability;
	assert_eq!(reorganised, Selectability::Arriving(Arriving::Minting));

	set_status(&wallet.db, load, "FINALIZED_SUCCESS", None);
	let state = wallet.state(&entry);
	assert_eq!(state.class, AssetClass::Entry(EntryClass::Expired));
	assert_eq!(state.selectability, Selectability::Never);
}

/// The recycling sweep may lock away only a share of the purse. Value that is
/// gone must not raise that share.
#[test]
fn value_that_left_the_wallet_does_not_raise_the_recycling_budget() {
	let wallet = Wallet::new(recycling_policy());
	let older = wallet.coin(1, 9);
	let old = wallet.coin(1, 3);
	wallet.coin(2, 0);
	let spent_elsewhere = wallet.coin(6, 0);
	wallet.observe_coin(spent_elsewhere, CoinRead::Absent);
	assert_eq!(wallet.due_coins(PurseId::MAIN), [older]);
	assert_eq!(wallet.state(&old).selectability, Selectability::Now);
}

#[test]
fn an_exported_coin_reports_what_became_of_it() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let minting = wallet.allocate(AssetKind::Coin, 2);
	let record = wallet.register(mint(minting), "PENDING", None);
	wallet.disclose(minting);
	assert_eq!(wallet.export_status(&minting), Some(ExportStatus::NotYetMinted));
	set_status(&wallet.db, record, "FAILURE", Some("ABANDONED"));
	assert_eq!(wallet.export_status(&minting), Some(ExportStatus::NeverMinted));

	let claimed = wallet.coin(2, 0);
	wallet.disclose(claimed);
	wallet.observe_coin(claimed, CoinRead::Absent);
	assert_eq!(wallet.export_status(&claimed), Some(ExportStatus::Claimed { stable: false }));
	block_on(wallet.db.write(move |tx| {
		commit_marks(tx, &[claimed])?;
		record_final_claims(tx, &[claimed], NOW)
	}))
	.unwrap();
	assert_eq!(wallet.export_status(&claimed), Some(ExportStatus::Claimed { stable: true }));
}

/// The user takes back a cheque that nobody claimed. The payee must not appear to
/// have claimed it.
#[test]
fn a_coin_that_a_reclaim_moved_back_is_not_claimed() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(2, 0);
	wallet.disclose(coin);
	let reclaim = OpKey { scope: b"p".to_vec(), id: [9; 32] };
	let key = reclaim.clone();
	block_on(wallet.db.write_interactive(move |tx| begin(tx, &key, OpKind::Reclaim, b""))).unwrap();
	let engine = unbuilt_engine(wallet.db.clone());
	let record =
		register_rows(&engine, &reclaim, Admission::Reclaim, vec![spend(coin)]).unwrap()[0];
	assert_eq!(wallet.export_status(&coin), Some(ExportStatus::AwaitingPayee));
	set_status(&wallet.db, record, "PENDING_SUCCESS", None);
	assert_eq!(wallet.export_status(&coin), Some(ExportStatus::Reclaimed { stable: false }));
	set_status(&wallet.db, record, "FINALIZED_SUCCESS", None);
	assert_eq!(wallet.export_status(&coin), Some(ExportStatus::Reclaimed { stable: true }));
}

/// An export that was given up keeps the list of its coins. Once the user spends such
/// a coin, it must not read as claimed by a payee.
#[test]
fn a_coin_without_a_disclosure_mark_has_no_export_status() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(2, 0);
	wallet.observe_coin(coin, CoinRead::Absent);
	assert_eq!(wallet.export_status(&coin), None);
}

#[test]
fn an_entry_in_use_or_consumed_is_never_selectable() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe_entry(entry, in_ring(5, 5, false, None), NOW - 10);
	let record = wallet.register(spend(entry), "PENDING", None);
	let state = wallet.state(&entry);
	assert!(matches!(state.class, AssetClass::Entry(EntryClass::InUse(_))));
	assert_eq!(state.selectability, Selectability::Never);
	set_status(&wallet.db, record, "FINALIZED_SUCCESS", None);
	assert_eq!(wallet.state(&entry).class, AssetClass::Entry(EntryClass::Consumed));
}
