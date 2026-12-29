//! A coin whose value on chain is not the one that the ledger expects.

use super::*;
use crate::coinage::classification::{
	Arriving, AssetClass, ClassifiedAsset, CoinClass, Selectability, WalletFacts, classify_purse,
	find_own_coin,
};

/// The exponent of the coin that a payer shows. The claim is registered with it.
const SHOWN: i8 = 2;
/// The exponent of the coin that the payer puts at the account instead.
const EXCHANGED: i8 = 0;

/// The claim of a peer's coin of exponent [`SHOWN`].
struct Claim {
	bench: Bench,
	id: DurableTxId,
	peer_coin: PeerCoin,
	output: Asset,
}

impl Claim {
	/// A claim that waits, whose coin a block has shown.
	fn registered() -> Self {
		let bench = Bench::new();
		let (id, peer_coin, output) = bench.claim(1);
		bench.put_coin(peer_coin.account(), SHOWN);
		bench.observe();
		Self { bench, id, peer_coin, output }
	}

	/// Moves the coin that is at the payer's account to ours, as the claim does.
	fn land(&self) {
		let mut coins = self.bench.chain.best_state.coins.lock();
		let coin = coins.remove(&self.peer_coin.account()).unwrap();
		coins.insert(own_keys().coin_account(&self.output).unwrap(), coin);
	}

	fn set_status(&self, status: &'static str) {
		set_status(&self.bench.wallet.db, self.id, status, None);
	}

	/// The exponent that the ledger has for the claimed coin.
	fn value(&self) -> i8 {
		let view = self.bench.wallet.view();
		view.asset(&self.output).expect("the value is known").exponent.to_chain()
	}

	fn class(&self) -> AssetClass {
		self.classified().class().clone()
	}

	fn selectability(&self) -> Selectability {
		self.classified().selectability()
	}

	/// The claimed coin, which is the only one of the wallet.
	fn classified(&self) -> ClassifiedAsset {
		let (view, params) = (self.bench.wallet.view(), chain_params());
		let facts = WalletFacts { view: &view, quota: None, now: NOW, params: &params };
		classify_purse(facts, PurseId::MAIN).remove(0)
	}

	/// Runs a round, and returns how many rows it wrote.
	fn count_rows_of_round(&self) -> u64 {
		let count = || {
			let changes = self.bench.wallet.db.write(|tx| Ok(tx.total_changes()));
			block_on(changes).unwrap()
		};
		let before = count();
		self.bench.observe();
		count() - before
	}
}

/// The payer shows a large coin and puts a small one in its place. The chain takes the
/// claim, because a transfer names no value. Without this the wallet would count money that
/// it never got.
#[test]
fn a_coin_that_is_exchanged_before_its_claim_is_sent_counts_with_its_real_value() {
	let claim = Claim::registered();
	claim.bench.put_coin(claim.peer_coin.account(), EXCHANGED);
	claim.bench.observe();
	assert_eq!(claim.value(), SHOWN, "the claim has not landed");

	claim.set_status("PENDING");
	claim.land();
	claim.set_status("PENDING_SUCCESS");
	claim.bench.observe();

	assert_eq!(claim.value(), EXCHANGED);
	assert_eq!(claim.class(), AssetClass::Coin(CoinClass::Available));
}

#[test]
fn a_coin_that_is_exchanged_after_its_claim_was_sent_counts_with_its_real_value() {
	let claim = Claim::registered();
	claim.set_status("PENDING");
	claim.bench.put_coin(claim.peer_coin.account(), EXCHANGED);
	claim.land();
	claim.set_status("FINALIZED_SUCCESS");

	claim.bench.observe();

	assert_eq!(claim.value(), EXCHANGED);
}

/// The block can be read before the result of the claim is stored. No later read of the coin
/// shows anything new then, and the value has to be corrected all the same.
#[test]
fn a_value_is_corrected_also_when_the_claim_succeeds_after_the_read() {
	let claim = Claim::registered();
	claim.set_status("PENDING");
	claim.bench.put_coin(claim.peer_coin.account(), EXCHANGED);
	claim.land();
	claim.bench.observe();
	assert_eq!(claim.value(), SHOWN);

	claim.set_status("PENDING_SUCCESS");
	claim.bench.observe();

	assert_eq!(claim.value(), EXCHANGED);
}

/// Somebody who learns our account can put a coin there. If its value were taken over, the
/// oracle would hold it for the coin of the claim, and the claim for landed. If it counted as
/// ours, one cent would show as the whole payment, and could be spent as that.
#[test]
fn a_coin_at_our_account_changes_no_value_before_the_claim_has_succeeded() {
	let claim = Claim::registered();
	claim.bench.put_coin(own_keys().coin_account(&claim.output).unwrap(), EXCHANGED);

	for status in ["PENDING_SUBMISSION", "PENDING"] {
		claim.set_status(status);
		claim.bench.observe();
		assert_eq!(claim.value(), SHOWN, "{status}");
		assert_eq!(claim.class(), AssetClass::Coin(CoinClass::Minting), "{status}");
		assert_eq!(claim.selectability(), Selectability::Arriving(Arriving::Minting), "{status}");
	}
}

/// Anybody can create a coinage instance, so the payer can put a worthless coin there. It
/// must not stay in the arriving balance for ever.
#[test]
fn a_coin_that_is_exchanged_for_one_of_another_instance_counts_nowhere() {
	let claim = Claim::registered();
	let worthless = ChainCoin { instance: 1, value: SHOWN, age: 0, locked_until: None };
	let account = own_keys().coin_account(&claim.output).unwrap();
	claim.bench.chain.best_state.coins.lock().insert(account, worthless);
	claim.set_status("PENDING");
	claim.bench.observe();
	assert_eq!(claim.class(), AssetClass::Coin(CoinClass::Minting), "the claim has not landed");

	for status in ["PENDING_SUCCESS", "FINALIZED_SUCCESS"] {
		claim.set_status(status);
		claim.bench.observe();
		assert_eq!(claim.class(), AssetClass::Coin(CoinClass::Gone), "{status}");
	}
}

/// A split is broadcast before it lands, so a stranger can see its new accounts and put one
/// cent at one of them. The chain then refuses the split, and nothing of it has happened.
#[test]
fn a_strangers_cent_at_an_output_of_a_split_changes_no_value() {
	let bench = Bench::new();
	let (coin, output) = (bench.wallet.add_coin(3), bench.fresh_coin());
	let split = bench.register(1, &[coin], &[output]);
	set_status(&bench.wallet.db, split, "PENDING", None);
	bench.put_coin(own_keys().coin_account(&coin).unwrap(), 3);
	bench.put_coin(own_keys().coin_account(&output).unwrap(), 0);

	bench.observe();

	let view = bench.wallet.view();
	assert_eq!(view.asset(&output).unwrap().exponent, Exponent::new(2).unwrap());
	assert_eq!(view.asset(&coin).unwrap().exponent, Exponent::new(3).unwrap());
	assert_eq!(find_own_coin(&output, &view), None);
}

/// Nearly every claim brings the expected coin. A write at each block would wake everyone
/// who observes the assets.
#[test]
fn a_claim_that_brings_the_expected_coin_writes_only_what_a_block_showed() {
	let claim = Claim::registered();
	claim.land();
	claim.set_status("PENDING_SUCCESS");

	assert_eq!(claim.count_rows_of_round(), 2, "the coin left one account and is at the other");
	assert_eq!(claim.count_rows_of_round(), 0);
	assert_eq!(claim.value(), SHOWN);
}
