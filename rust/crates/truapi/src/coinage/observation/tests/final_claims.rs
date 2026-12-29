//! When the claim of a handed-out coin is final.

use super::*;

impl Bench {
	/// Hands out `coin` for good.
	pub fn hand_out(&self, coin: Asset) {
		let mark = move |tx: &rusqlite::Transaction<'_>| {
			mark_disclosed(tx, &[coin]).expect("the coin is free");
			commit_marks(tx, &[coin])
		};
		block_on(self.wallet.db.write(mark)).unwrap();
	}

	/// Creates `coin` in a transaction that is final in block `block`, or in one that
	/// the durability layer knows no block of.
	fn mint(&self, coin: Asset, block: Option<u32>) {
		let mint = self.register(1, &[], &[coin]);
		set_status(&self.wallet.db, mint, "FINALIZED_SUCCESS", None);
		let set_block = move |tx: &rusqlite::Transaction<'_>| {
			let hash = block.map(|_| [1u8; 32].to_vec());
			tx.execute(
				"UPDATE durable_tx SET success_number = ?1, success_hash = ?2 WHERE id = ?3",
				rusqlite::params![block, hash, mint.0],
			)?;
			Ok(())
		};
		block_on(self.wallet.db.write(set_block)).unwrap();
	}

	fn export_status(&self, coin: Asset) -> Option<ExportStatus> {
		export_status(&coin, &self.wallet.view())
	}

	/// Runs a round while block `finalized` is finalized.
	fn observe_with_finalized(&self, finalized: u64) {
		*self.chain.finalized.lock() = Some(finalized);
		self.observe();
	}
}

/// The app reconnects to a node whose finalized block is from before the coin
/// existed. The coin is absent there because it has not been created yet, not
/// because the payee took it.
#[test]
fn a_finalized_read_before_the_mint_marks_no_claim() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(2);
	bench.mint(coin, Some(30));
	bench.hand_out(coin);

	bench.observe_with_finalized(29);
	assert_eq!(bench.wallet.view().claimed_at(&coin), None);
	assert_eq!(bench.export_status(coin), Some(ExportStatus::Claimed { stable: false }));

	bench.observe_with_finalized(30);
	assert_eq!(bench.wallet.view().claimed_at(&coin), Some(NOW));
	assert_eq!(bench.export_status(coin), Some(ExportStatus::Claimed { stable: true }));
}

/// Nothing is concluded from a node that still syncs, also when the block that it calls
/// finalized is newer than the coin.
#[test]
fn a_node_that_is_behind_makes_no_claim_final() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(2);
	let account = own_keys().coin_account(&coin).unwrap();
	bench.mint(coin, Some(30));
	bench.hand_out(coin);
	bench.put_coin(account, 2);
	bench.observe_with_finalized(50);
	bench.chain.best_state.coins.lock().remove(&account);

	bench.observe_with_finalized(40);
	assert_eq!(bench.wallet.view().claimed_at(&coin), None);

	bench.observe_with_finalized(51);
	assert_eq!(bench.wallet.view().claimed_at(&coin), Some(NOW));
}

/// After a restart the oracle can prove a mint without finding its block. A scan and
/// an import know no mint at all. The block that first showed the coin counts then.
#[test]
fn a_claim_is_final_without_a_known_mint_block() {
	for has_mint in [true, false] {
		let bench = Bench::new();
		let coin = bench.wallet.add_coin(2);
		if has_mint {
			bench.mint(coin, None);
		}
		bench.hand_out(coin);
		let committed = Disclosure::Committed { claimed_at: None };
		assert_eq!(bench.wallet.view().disclosure(&coin), Some(committed));

		bench.observe_with_finalized(0);
		assert_eq!(bench.wallet.view().claimed_at(&coin), None, "block 1 first showed the coin");
		bench.observe_with_finalized(1);
		assert_eq!(bench.wallet.view().claimed_at(&coin), Some(NOW));
	}
}

/// Nobody knows since when the coin exists, so its absence proves nothing.
#[test]
fn a_coin_without_a_mint_block_that_no_block_showed_is_never_claimed() {
	let bench = Bench::new();
	let coin = bench.fresh_coin();
	bench.mint(coin, None);
	bench.hand_out(coin);

	bench.observe_with_finalized(1_000);

	assert_eq!(bench.wallet.view().claimed_at(&coin), None);
	assert_eq!(bench.export_status(coin), Some(ExportStatus::AwaitingPayee));
}

/// The app was closed while the payment was built and claimed, so no round has ever
/// seen the coin. The payment must still read as claimed.
#[test]
fn a_coin_claimed_before_any_round_saw_it_is_claimed_for_good() {
	let bench = Bench::new();
	let coin = bench.fresh_coin();
	bench.mint(coin, Some(5));
	bench.hand_out(coin);

	bench.observe_with_finalized(6);

	assert_eq!(bench.export_status(coin), Some(ExportStatus::Claimed { stable: true }));
}

/// A reorganisation can still bring the coin back.
#[test]
fn a_coin_that_the_finalized_block_still_shows_is_not_claimed_for_good() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(2);
	bench.mint(coin, Some(5));
	bench.hand_out(coin);
	let account = own_keys().coin_account(&coin).unwrap();
	let on_chain = ChainCoin { instance: 0, value: 2, age: 0, locked_until: None };
	bench.chain.split_finalized_state().coins.lock().insert(account, on_chain);

	bench.observe_with_finalized(6);

	assert_eq!(bench.wallet.view().claimed_at(&coin), None);
}

/// The payer's own reclaim emptied the account, so the payee did not claim the coin.
#[test]
fn a_coin_that_a_reclaim_takes_back_is_not_claimed_for_good() {
	let bench = Bench::new();
	let coin = bench.wallet.add_coin(2);
	bench.mint(coin, Some(5));
	bench.hand_out(coin);
	let reclaim = bench.register(2, &[coin], &[]);
	set_status(&bench.wallet.db, reclaim, "PENDING_SUCCESS", None);

	bench.observe_with_finalized(6);

	assert_eq!(bench.wallet.view().claimed_at(&coin), None);
}
