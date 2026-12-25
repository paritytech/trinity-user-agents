use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		Exponent, PolicyValues, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, PurseId,
		RecycleAge,
		ledger::{
			AssetKind, AssetRecord, BlockRef, CoinOnChain, CoinRead, EntryOnChain, EntryRead,
			ReadOutcome, allocate, create_purse, mark_disclosed, record_final_claims,
			record_found_assets, record_observations, snapshot,
		},
		registration::{Admission, RecordAssets},
		testing::{
			chain_params, observe_allowance, reads_at_block_one, register_rows, set_status,
			started_store, unbuilt_engine,
		},
	},
	durable::DurableTxId,
	installation::InstallationId,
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
		let db = started_store(policy);
		block_on(db.write(|tx| observe_allowance(tx, 20))).unwrap();
		Self { db, operations: 0 }
	}

	fn allocate(&self, kind: AssetKind, exponent: u8) -> Asset {
		let outputs = [Exponent::new(exponent).unwrap()];
		block_on(self.db.write(move |tx| allocate(tx, PurseId::MAIN, kind, &outputs))).unwrap()[0]
	}

	fn observe(&self, asset: Asset, read: ReadOutcome, now: u64) {
		let reads = reads_at_block_one(vec![(Subject::Asset(asset), read)]);
		block_on(self.db.write(move |tx| record_observations(tx, &reads, now, 255))).unwrap();
	}

	fn coin(&self, exponent: u8, age: u32) -> Asset {
		let coin = self.allocate(AssetKind::Coin, exponent);
		self.observe(coin, present(exponent, age, None), NOW);
		coin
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

	fn state(&self, asset: &Asset) -> AssetState {
		classify(asset, &block_on(self.db.read(snapshot)).unwrap(), NOW, &chain_params())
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

fn present(exponent: u8, age: u32, locked_until: Option<u64>) -> ReadOutcome {
	let exponent = Exponent::new(exponent).unwrap();
	ReadOutcome::Coin(CoinRead::Present(CoinOnChain { exponent, age, locked_until }))
}

fn spend(input: Asset) -> RecordAssets {
	RecordAssets { inputs: vec![input], ..RecordAssets::default() }
}

fn mint(output: Asset) -> RecordAssets {
	RecordAssets { outputs: vec![output], ..RecordAssets::default() }
}

fn in_ring(included: u32, members: u32, closed: bool, expires_at: Option<u64>) -> ReadOutcome {
	ReadOutcome::Entry(EntryRead::Included(EntryOnChain {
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
	}))
}

/// `read` of an entry in a ring where `count` members are unloaded.
fn with_unloaded(read: ReadOutcome, count: u32) -> ReadOutcome {
	match read {
		ReadOutcome::Entry(EntryRead::Included(entry)) => {
			ReadOutcome::Entry(EntryRead::Included(EntryOnChain { unloaded: Some(count), ..entry }))
		},
		other => other,
	}
}

#[test]
fn a_coin_takes_the_first_class_line_that_applies() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let available = wallet.coin(2, 0);
	assert_eq!(wallet.state(&available).class, Class::Coin(CoinClass::Available));

	let held = wallet.coin(2, 0);
	wallet.register(spend(held), "PENDING", None);
	assert!(matches!(wallet.state(&held).class, Class::Coin(CoinClass::InUse(_))));

	let spent = wallet.coin(2, 0);
	wallet.register(spend(spent), "FINALIZED_SUCCESS", None);
	assert_eq!(wallet.state(&spent).class, Class::Coin(CoinClass::Spent));

	let freed = wallet.coin(2, 0);
	wallet.register(spend(freed), "FAILURE", Some("REJECTED"));
	assert_eq!(
		wallet.state(&freed).class,
		Class::Coin(CoinClass::Available),
		"a failed consumer frees it"
	);

	let minting = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(minting), "PENDING_SUCCESS", None);
	assert_eq!(
		wallet.state(&minting).class,
		Class::Coin(CoinClass::Minting),
		"best-chain success settles nothing"
	);

	let received = wallet.coin(1, 0);
	wallet.register(mint(received), "PENDING_SUCCESS", None);
	assert_eq!(wallet.state(&received).class, Class::Coin(CoinClass::Available));

	let void = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(void), "FAILURE", Some("EXPIRED"));
	assert_eq!(wallet.state(&void).class, Class::Coin(CoinClass::Void));

	let exported = wallet.coin(3, 0);
	block_on(wallet.db.write(move |tx| mark_disclosed(tx, &[exported])))
		.unwrap()
		.unwrap();
	let state = wallet.state(&exported);
	assert_eq!(
		(state.class, state.selectability),
		(Class::Coin(CoinClass::Exported), Selectability::Never)
	);
	assert_eq!(state.export, Some(ExportStatus::AwaitingPayee));
}

#[test]
fn a_coin_is_arriving_before_it_is_held_back() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let unseen = wallet.allocate(AssetKind::Coin, 0);
	assert_eq!(
		wallet.state(&unseen).selectability,
		Selectability::Arriving(Arriving::NeverObserved)
	);
	assert_eq!(wallet.state(&unseen).observed, Observed::Never, "never read as zero");

	let locked = wallet.allocate(AssetKind::Coin, 0);
	wallet.observe(locked, present(0, 0, Some(NOW + 1)), NOW);
	assert_eq!(wallet.state(&locked).selectability, Selectability::Arriving(Arriving::Locked));
	let unlocked = wallet.allocate(AssetKind::Coin, 0);
	wallet.observe(unlocked, present(0, 0, Some(NOW)), NOW);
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
	let view = block_on(wallet.db.read(snapshot)).unwrap();
	// Total 14 cents; the cap is 2.8: the first coin takes the unavailable value to 2, the second
	// to 4.
	assert_eq!(
		coins_due_for_recycling(&view, PurseId::MAIN, NOW, &chain_params()),
		[oldest, older]
	);
	assert_eq!(wallet.state(&oldest).selectability, Selectability::HeldBack(HeldBack::RecycleDue));
	assert_eq!(
		wallet.state(&old).selectability,
		Selectability::Now,
		"the cap holds it back from recycling"
	);
	assert_eq!(wallet.state(&young).selectability, Selectability::Now);
}

/// Value found under the identifier of a new purse counts in the main purse. If the
/// coin were judged by the new purse, the balance would show it as spendable
/// while the sweep takes it.
#[test]
fn a_recovered_coin_is_judged_by_the_purse_that_holds_it() {
	let wallet = Wallet::new(balanced());
	let new_purse = block_on(wallet.db.write(|tx| create_purse(tx, "new".into(), Vec::new(), 0)));
	let purse = new_purse.unwrap();
	let recovered = Asset::Coin { purse, installation: InstallationId([1; 32]), index: 0 };
	let record = AssetRecord { asset: recovered, exponent: Exponent::new(3).unwrap() };
	let block = BlockRef { number: 1, hash: [1; 32] };
	block_on(wallet.db.write(move |tx| {
		record_found_assets(tx, block, &[(record, present(3, 5, None))], NOW, 255)
	}))
	.unwrap();

	let selectability = wallet.state(&recovered).selectability;

	assert_eq!(selectability, Selectability::HeldBack(HeldBack::RecycleDue));
}

#[test]
fn an_entry_walks_from_arriving_through_held_back_to_ready() {
	let wallet = Wallet::new(balanced());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	// The key is first seen included at NOW.
	let at = |read: ReadOutcome, now: u64| {
		wallet.observe(entry, read, NOW);
		classify(&entry, &block_on(wallet.db.read(snapshot)).unwrap(), now, &chain_params())
			.selectability
	};
	assert_eq!(
		wallet.state(&entry).selectability,
		Selectability::Arriving(Arriving::NeverObserved)
	);
	assert_eq!(
		at(ReadOutcome::Entry(EntryRead::Onboarding), NOW),
		Selectability::Arriving(Arriving::Minting)
	);
	assert_eq!(at(in_ring(0, 1, false, None), NOW), Selectability::Arriving(Arriving::NotIncluded));
	let later = NOW + 61;
	assert_eq!(
		at(in_ring(10, 10, false, None), later),
		Selectability::HeldBack(HeldBack::RingBelowThreshold)
	);
	let eight_unclaimed = || with_unloaded(in_ring(40, 40, false, None), 32);
	assert_eq!(at(eight_unclaimed(), NOW + 599), Selectability::HeldBack(HeldBack::Dwell));
	assert_eq!(at(eight_unclaimed(), NOW + 600), Selectability::Now, "ten minutes among eight");
	assert_eq!(
		at(in_ring(154, 154, false, None), later),
		Selectability::Now,
		"20 percent of 767 members"
	);
	let view = block_on(wallet.db.read(snapshot)).unwrap();
	let state = classify(&entry, &view, later, &chain_params());
	assert_eq!(state.class, Class::Entry { ring: RingAxis::Ready, local: EntryLocal::Available });
}

#[test]
fn an_entry_near_expiry_is_left_to_the_rescue_and_an_expired_one_is_gone() {
	let wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe(entry, in_ring(5, 5, true, Some(NOW + DAY)), NOW - 10);
	assert_eq!(wallet.state(&entry).selectability, Selectability::Arriving(Arriving::RescueMargin));
	wallet.observe(entry, in_ring(5, 5, true, Some(NOW + 30 * DAY)), NOW);
	assert_eq!(wallet.state(&entry).selectability, Selectability::Now);
	wallet.observe(entry, ReadOutcome::Entry(EntryRead::Absent), NOW);
	let state = wallet.state(&entry);
	assert_eq!(state.class, Class::Entry { ring: RingAxis::Expired, local: EntryLocal::Available });
	assert_eq!(state.selectability, Selectability::Never);
}

/// The verdict on the creating transaction can come before the first read of the
/// block that holds the coin. The coin is on its way then, and not gone.
#[test]
fn a_coin_that_no_block_has_shown_is_still_arriving() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let coin = wallet.allocate(AssetKind::Coin, 1);
	wallet.register(mint(coin), "FINALIZED_SUCCESS", None);
	wallet.observe(coin, ReadOutcome::Coin(CoinRead::Absent), NOW);
	let state = wallet.state(&coin);
	assert_eq!(state.class, Class::Coin(CoinClass::Minting));
	assert_eq!(state.selectability, Selectability::Arriving(Arriving::Minting));
}

/// Without the first sight, the voucher would stay in the arriving balance for
/// good. Its ring is cleaned up, but no block ever showed it included.
#[test]
fn an_entry_whose_ring_was_cleaned_up_counts_nowhere() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	let load = wallet.register(mint(entry), "PENDING_SUCCESS", None);
	wallet.observe(entry, ReadOutcome::Entry(EntryRead::Onboarding), NOW);
	wallet.observe(entry, ReadOutcome::Entry(EntryRead::Absent), NOW);
	let reorganised = wallet.state(&entry).selectability;
	assert_eq!(reorganised, Selectability::Arriving(Arriving::Minting));

	set_status(&wallet.db, load, "FINALIZED_SUCCESS", None);
	let state = wallet.state(&entry);
	assert_eq!(state.class, Class::Entry { ring: RingAxis::Expired, local: EntryLocal::Available });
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
	wallet.observe(spent_elsewhere, ReadOutcome::Coin(CoinRead::Absent), NOW);
	let view = block_on(wallet.db.read(snapshot)).unwrap();
	assert_eq!(coins_due_for_recycling(&view, PurseId::MAIN, NOW, &chain_params()), [older]);
	assert_eq!(wallet.state(&old).selectability, Selectability::Now);
}

#[test]
fn a_ring_closed_below_every_rule_is_degraded_and_held_back() {
	let wallet = Wallet::new(balanced());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe(entry, in_ring(12, 12, true, Some(NOW + 30 * DAY)), NOW - 1000);
	let state = wallet.state(&entry);
	assert_eq!(
		state.class,
		Class::Entry { ring: RingAxis::Degraded(12), local: EntryLocal::Available }
	);
	assert_eq!(state.selectability, Selectability::HeldBack(HeldBack::RingBelowThreshold));
}

#[test]
fn an_exported_coin_reports_what_became_of_it() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let minting = wallet.allocate(AssetKind::Coin, 2);
	let record = wallet.register(mint(minting), "PENDING", None);
	block_on(wallet.db.write(move |tx| mark_disclosed(tx, &[minting])))
		.unwrap()
		.unwrap();
	assert_eq!(wallet.state(&minting).export, Some(ExportStatus::NotYetMinted));
	set_status(&wallet.db, record, "FAILURE", Some("ABANDONED"));
	assert_eq!(wallet.state(&minting).export, Some(ExportStatus::NeverMinted));

	let claimed = wallet.coin(2, 0);
	block_on(wallet.db.write(move |tx| mark_disclosed(tx, &[claimed])))
		.unwrap()
		.unwrap();
	wallet.observe(claimed, ReadOutcome::Coin(CoinRead::Absent), NOW);
	assert_eq!(wallet.state(&claimed).export, Some(ExportStatus::Claimed { stable: false }));
	block_on(wallet.db.write(move |tx| record_final_claims(tx, &[claimed], NOW))).unwrap();
	assert_eq!(wallet.state(&claimed).export, Some(ExportStatus::Claimed { stable: true }));
}

#[test]
fn an_entry_in_use_or_consumed_is_never_selectable() {
	let mut wallet = Wallet::new(PrivacyPolicy::fastest());
	let entry = wallet.allocate(AssetKind::Entry, 4);
	wallet.observe(entry, in_ring(5, 5, false, None), NOW - 10);
	let record = wallet.register(spend(entry), "PENDING", None);
	let state = wallet.state(&entry);
	assert!(matches!(state.class, Class::Entry { local: EntryLocal::InUse(_), .. }));
	assert_eq!(state.selectability, Selectability::Never);
	set_status(&wallet.db, record, "FINALIZED_SUCCESS", None);
	assert!(matches!(wallet.state(&entry).class, Class::Entry { local: EntryLocal::Consumed, .. }));
}
