//! What the oracle proves about sent transactions.

use subxt::utils::{AccountId32, H256};

use super::{super::oracle::CoinageOracle, *};
use crate::{
	coinage::{
		chain::CoinageChain,
		ledger::mark_disclosed,
		testing::{mint, register_with_status, spend},
		tokens::{TokenId, token_period_number},
	},
	durable::{CompletionOracle, DurableTxEntry, DurableTxStatus, HeadKind, Window},
	runtime::personhood::PersonhoodCollection,
};

/// The sent attempt of `record`.
pub fn sent(record: DurableTxId) -> DurableTxEntry {
	DurableTxEntry {
		id: record,
		domain: coinage_domain(),
		group: None,
		tx_hash: H256::zero(),
		window: Window { birth: 1, period: 64 },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: None,
	}
}

/// What one block proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proven {
	Completed,
	NotCompleted,
	Nothing,
}

/// What the finalized block proves.
fn proven(bench: &Bench, record: DurableTxId) -> Proven {
	proven_at(bench, record, HeadKind::Finalized)
}

fn proven_at(bench: &Bench, record: DurableTxId, head: HeadKind) -> Proven {
	let oracle = CoinageOracle::new(Arc::new(bench.deps()));
	let heads = block_on(bench.chain.heads()).unwrap();
	let entry = sent(record);
	let pass = block_on(oracle.open_pass(core::slice::from_ref(&entry), &heads)).ok().unwrap();
	let completed = pass.proven_completed(&entry, head.clone());
	let not_completed = pass.proven_not_completed(&entry, head);
	match (completed, not_completed) {
		(true, false) => Proven::Completed,
		(false, true) => Proven::NotCompleted,
		(false, false) => Proven::Nothing,
		(true, true) => panic!("the block proves both"),
	}
}

/// A transfer of an own coin into a fresh one, with the accounts of both.
struct Transfer {
	bench: Bench,
	record: DurableTxId,
	input: Asset,
	output: Asset,
}

impl Transfer {
	fn new() -> Self {
		let bench = Bench::new();
		let (input, output) = (bench.wallet.add_coin(2), bench.fresh_coin(2));
		let assets = RecordAssets { inputs: vec![input], outputs: vec![output] };
		let record = bench.register(1, assets, until_deadline(Call::Transfer));
		Self { bench, record, input, output }
	}

	/// What a block proves that holds `coin` at the account of `asset`.
	fn proven_with(&self, asset: Asset, coin: ChainCoin) -> Proven {
		self.bench.put_coin(asset_keys().coin_account(&asset).unwrap(), coin);
		proven(&self.bench, self.record)
	}
}

#[test]
fn a_present_output_proves_completion() {
	let transfer = Transfer::new();
	assert_eq!(transfer.proven_with(transfer.output, chain_coin()), Proven::Completed);
}

/// A sent spend can have taken the output already, so it says nothing when it is
/// absent. The transfer may have landed.
#[test]
fn an_absent_output_proves_nothing_once_a_later_spend_uses_it() {
	let transfer = Transfer::new();
	assert_eq!(proven(&transfer.bench, transfer.record), Proven::NotCompleted);

	let outputs = vec![transfer.bench.fresh_coin(2)];
	let spend = RecordAssets { inputs: vec![transfer.output], outputs };
	transfer.bench.register(2, spend, until_deadline(Call::Transfer));
	assert_eq!(proven(&transfer.bench, transfer.record), Proven::Nothing);
}

/// The verdict on a transaction rests on the finalized block, because a
/// reorganisation can still drop what the best one shows.
#[test]
fn each_head_proves_only_what_it_shows() {
	let transfer = Transfer::new();
	let account = |asset: Asset| asset_keys().coin_account(&asset).unwrap();
	let finalized = transfer.bench.chain.split_finalized_state();
	finalized.coins.lock().insert(account(transfer.input), chain_coin());
	transfer.bench.put_coin(account(transfer.output), chain_coin());
	let proven_at = |head| proven_at(&transfer.bench, transfer.record, head);

	assert_eq!(proven_at(HeadKind::Finalized), Proven::NotCompleted);
	assert_eq!(proven_at(HeadKind::Best), Proven::Completed);
}

#[test]
fn an_available_input_proves_the_transfer_has_not_completed() {
	let transfer = Transfer::new();
	assert_eq!(transfer.proven_with(transfer.input, chain_coin()), Proven::NotCompleted);
}

#[test]
fn a_locked_input_shows_a_failed_dispatch_so_nothing_is_claimed() {
	let transfer = Transfer::new();
	let locked = ChainCoin { locked_until: Some(NOW + 60), ..chain_coin() };
	assert_eq!(transfer.proven_with(transfer.input, locked), Proven::Nothing);
}

#[test]
fn a_coin_of_another_value_at_an_output_account_proves_nothing() {
	let transfer = Transfer::new();
	let other = ChainCoin { value: 5, ..chain_coin() };
	assert_eq!(transfer.proven_with(transfer.output, other), Proven::Nothing);
}

/// A failed read is not an absent coin.
#[test]
fn a_failed_read_proves_nothing() {
	let transfer = Transfer::new();
	transfer.bench.chain.failing.store(true, Ordering::SeqCst);
	assert_eq!(proven(&transfer.bench, transfer.record), Proven::Nothing);
}

/// What the finalized block proves about a sent payment of a coin whose mint has
/// `status`. The block shows neither coin, and the payee has the key of the new one,
/// so the coins alone prove nothing.
fn sent_payment_of_a_coin_with_a_mint(
	status: &'static str,
	failure: Option<&'static str>,
) -> Proven {
	let bench = Bench::new();
	let coin = bench.fresh_coin(2);
	register_with_status(&bench.wallet.db, 8, mint(coin), status, failure);
	let payment = sent_payment(&bench, coin);
	proven(&bench, payment)
}

/// A sent payment of `coin` to a payee, who has the key of the new coin.
fn sent_payment(bench: &Bench, coin: Asset) -> DurableTxId {
	let paid = bench.fresh_coin(2);
	let payment = RecordAssets { inputs: vec![coin], outputs: vec![paid] };
	let record = bench.register(1, payment, until_deadline(Call::Transfer));
	hand_out(bench, paid);
	record
}

/// Marks `coin` as handed out, so somebody else may have its key.
fn hand_out(bench: &Bench, coin: Asset) {
	let disclose = move |tx: &rusqlite::Transaction<'_>| mark_disclosed(tx, &[coin]);
	block_on(bench.wallet.db.write_interactive(disclose)).unwrap();
}

/// A coin whose mint succeeded finally. The mint was valid for `period` blocks from block 1.
fn minted_coin(bench: &Bench, period: u32) -> Asset {
	let db = &bench.wallet.db;
	let coin = bench.fresh_coin(2);
	let mint = register_with_status(db, 8, mint(coin), "FINALIZED_SUCCESS", None);
	let update = "UPDATE durable_tx SET birth_number = 1, period = ?1 WHERE id = ?2";
	let set_window = move |tx: &rusqlite::Transaction<'_>| {
		tx.execute(update, (period, mint.0))?;
		Ok(())
	};
	block_on(db.write(set_window)).unwrap();
	coin
}

/// Nobody else has the key of the coin, so only the payment can have spent it. That holds
/// once the coin existed for good, which is when the window of its mint is closed. The
/// finalized block is block 10.
#[test]
fn a_coin_that_is_gone_proves_its_payment_once_the_window_of_its_mint_is_closed() {
	let payment_of_coin_minted_within = |period| {
		let bench = Bench::new();
		let coin = minted_coin(&bench, period);
		let payment = sent_payment(&bench, coin);
		proven(&bench, payment)
	};

	assert_eq!(payment_of_coin_minted_within(8), Proven::Completed);
	assert_eq!(payment_of_coin_minted_within(16), Proven::Nothing);
}

/// The payee has the key of the coin too. If it is gone, the payee may have taken it. If it
/// is there, the payee may have taken it and sent another one to the same account.
#[test]
fn a_coin_that_was_handed_out_proves_nothing_about_its_reclaim() {
	let bench = Bench::new();
	let coin = minted_coin(&bench, 8);
	hand_out(&bench, coin);
	let reclaimed = bench.fresh_coin(2);
	let assets = RecordAssets { inputs: vec![coin], outputs: vec![reclaimed] };
	let params = until_deadline(Call::Transfer).to_params();
	let engine = unbuilt_engine(bench.wallet.db.clone());
	let operation = OpKey::own([1; 32]);
	let registered =
		register_records(&engine, &operation, Admission::Reclaim, vec![(assets, params)]);
	let reclaim = registered.unwrap()[0];
	// The new coin proves nothing either once a later spend uses it.
	register_with_status(&bench.wallet.db, 9, spend(reclaimed), "PENDING", None);

	assert_eq!(proven(&bench, reclaim), Proven::Nothing);
	bench.put_coin(asset_keys().coin_account(&coin).unwrap(), chain_coin());
	assert_eq!(proven(&bench, reclaim), Proven::Nothing);
}

/// The later spend has taken the output already, so no block shows it any more.
#[test]
fn a_spend_of_the_output_that_succeeded_proves_completion() {
	let transfer = Transfer::new();
	let db = &transfer.bench.wallet.db;
	register_with_status(db, 2, spend(transfer.output), "FINALIZED_SUCCESS", None);

	assert_eq!(proven(&transfer.bench, transfer.record), Proven::Completed);
}

/// The spend of a coin whose mint was dropped by a reorganisation and then failed
/// for good can never have landed. Its blocks may be gone from every node, and
/// without this rule it would hold its other inputs for ever.
#[test]
fn a_sent_spend_whose_mint_failed_has_not_completed() {
	let of_failed_mint = sent_payment_of_a_coin_with_a_mint("FAILURE", Some("EXPIRED"));
	let of_open_mint = sent_payment_of_a_coin_with_a_mint("PENDING", None);

	assert_eq!(of_failed_mint, Proven::NotCompleted);
	assert_eq!(of_open_mint, Proven::Nothing);
}

fn token(period: u32) -> TokenId {
	TokenId::new(PersonhoodCollection::People, period, 0)
}

/// An unload whose entry the finalized block still shows, sent with `token`.
fn sent_unload(token: UnloadToken) -> (Bench, DurableTxId, Asset) {
	let bench = Bench::new();
	let entry = bench.wallet.add_entry(ENTRY_EXPONENT, RING);
	bench.set_inclusion(entry, in_ring(RING, 1));
	let params = until_deadline(Call::UnloadToCoins).with_token(token);
	let record = bench.register(1, spend(entry), params);
	(bench, record, entry)
}

/// Whatever became of its token, an unload that left its entry in the ring has not
/// unloaded it. When the token of a sent unload is used up, its dispatch failed. When
/// the chain has forgotten the period, nothing can be read about the token. The
/// unload has to end in both cases, or it holds its entry until the ring is gone.
#[test]
fn a_sent_unload_has_not_completed_while_its_entry_is_there() {
	let current = token_period_number(NOW, &chain_params());
	let (bench, of_used_token, _) = sent_unload(UnloadToken::Picked(token(current)));
	let used = (current, bench.person.token_alias(token(current)));
	bench.chain.best_state.consumed_tokens.lock().insert(used);
	assert_eq!(proven(&bench, of_used_token), Proven::NotCompleted);

	let forgotten = UnloadToken::Picked(token(current - 2));
	let (bench, of_forgotten_period, _) = sent_unload(forgotten);
	assert_eq!(proven(&bench, of_forgotten_period), Proven::NotCompleted);

	// The apps never stored the token of an unload, so an imported one names none.
	let (bench, imported, _) = sent_unload(UnloadToken::Unknown);
	assert_eq!(proven(&bench, imported), Proven::NotCompleted);
}

#[test]
fn an_unloaded_entry_proves_that_its_unload_completed() {
	let current = token_period_number(NOW, &chain_params());
	let (bench, unload, entry) = sent_unload(UnloadToken::Picked(token(current)));
	bench.set_alias(entry, AliasState::Unloaded);

	assert_eq!(proven(&bench, unload), Proven::Completed);
}

/// A sent load of a top-up, with the entry that it creates.
fn sent_load() -> (Bench, DurableTxId, Asset) {
	let bench = Bench::new();
	let entry = allocate_asset(&bench.wallet.db, AssetKind::Entry, ENTRY_EXPONENT);
	let record = bench.register(1, mint(entry), until_deadline(Call::Load(AccountId32([8; 32]))));
	(bench, record, entry)
}

/// A load has no input that could still be there. Without its entry as a proof, one
/// that never landed would hold back every later top-up of its payer.
#[test]
fn a_sent_load_is_judged_by_the_entry_it_creates() {
	let (bench, load, entry) = sent_load();
	assert_eq!(proven(&bench, load), Proven::NotCompleted);

	bench.set_inclusion(entry, MemberInclusion::Onboarding);
	assert_eq!(proven(&bench, load), Proven::Completed);
}

/// The chain removes the entries of a ring when it cleans the ring up. The load may
/// have landed then, so it must not be judged failed.
#[test]
fn an_absent_entry_proves_nothing_once_its_ring_can_be_cleaned_up() {
	let (bench, load, _) = sent_load();
	let blocks_in_ring_lifetime = 90 * 24 * 3600 / 2;
	let birth = sent(load).window.birth;

	*bench.chain.best.lock() = Some(birth + blocks_in_ring_lifetime - 1);
	assert_eq!(proven(&bench, load), Proven::NotCompleted);
	*bench.chain.best.lock() = Some(birth + blocks_in_ring_lifetime);
	assert_eq!(proven(&bench, load), Proven::Nothing);
}

/// An onboarding entry was never in a ring, so no unload can have consumed
/// it; a suspended one holds no ring index to read its alias under, and may
/// have been unloaded before it left its ring.
#[test]
fn only_an_onboarding_entry_proves_its_alias_is_not_unloaded() {
	let proven_at = |inclusion| {
		let (bench, record, entry) = sent_unload(UnloadToken::Unknown);
		bench.set_inclusion(entry, inclusion);
		proven(&bench, record)
	};
	assert_eq!(proven_at(MemberInclusion::Onboarding), Proven::NotCompleted);
	assert_eq!(proven_at(MemberInclusion::Suspended), Proven::Nothing);
}

/// The lock of a failed dispatch holds the answer back only while the coin is locked. After
/// that the coin can be spent again, so the transfer must not stay open for ever.
#[test]
fn a_lock_that_has_ended_holds_no_answer_back() {
	let transfer = Transfer::new();
	let unlocked_again = ChainCoin { locked_until: Some(NOW), ..chain_coin() };
	assert_eq!(transfer.proven_with(transfer.input, unlocked_again), Proven::NotCompleted);
}

/// Somebody else put this coin there. The layer cannot even use it, so it does not show that
/// our transfer landed.
#[test]
fn a_coin_of_another_instance_at_an_output_account_proves_nothing() {
	let transfer = Transfer::new();
	let foreign = ChainCoin { instance: 7, ..chain_coin() };
	assert_eq!(transfer.proven_with(transfer.output, foreign), Proven::Nothing);
}

/// A failed dispatch leaves our own coin behind, so the lock of another coin at the account
/// is not from it. It must not hold the answer back, or the transfer stays open for ever.
#[test]
fn the_lock_of_another_coin_at_an_input_account_holds_no_answer_back() {
	for other in [ChainCoin { value: 5, ..chain_coin() }, ChainCoin { instance: 7, ..chain_coin() }]
	{
		let transfer = Transfer::new();
		let locked = ChainCoin { locked_until: Some(NOW + 60), ..other };
		assert_eq!(transfer.proven_with(transfer.input, locked), Proven::NotCompleted, "{other:?}");
	}
}

/// A sent claim of a peer's coin. Its new coin decides, because the peer has the key of the
/// old one too. The old one still tells when it is locked, which a failed dispatch of the
/// claim leaves behind.
#[test]
fn a_sent_claim_is_judged_by_the_coin_it_creates() {
	let bench = Bench::new();
	let received = bench.fresh_coin(2);
	let (claim, coin) = bench.claim_into(1, received);
	assert_eq!(proven(&bench, claim), Proven::NotCompleted, "neither coin is there");

	bench.put_coin(coin.account(), chain_coin());
	assert_eq!(proven(&bench, claim), Proven::NotCompleted, "the peer's coin is still there");
	let locked = ChainCoin { locked_until: Some(NOW + 60), ..chain_coin() };
	bench.put_coin(coin.account(), locked);
	assert_eq!(proven(&bench, claim), Proven::Nothing, "its dispatch may have failed");

	bench.put_coin(asset_keys().coin_account(&received).unwrap(), chain_coin());
	assert_eq!(proven(&bench, claim), Proven::Completed);
}

/// The entry is there, but nobody knows whether it was unloaded.
#[test]
fn an_unload_is_not_judged_while_the_alias_of_its_entry_cannot_be_read() {
	let (bench, unload, _) = sent_unload(UnloadToken::Unknown);
	assert_eq!(proven(&bench, unload), Proven::NotCompleted);

	bench.chain.failing_aliases.store(true, Ordering::SeqCst);

	assert_eq!(proven(&bench, unload), Proven::Nothing);
}

/// The payer knows the ownership proof of the key, and could load it into another coinage
/// instance. That does not show that our load landed.
#[test]
fn an_entry_that_was_loaded_into_another_instance_proves_nothing() {
	let (bench, load, entry) = sent_load();
	bench.set_inclusion(entry, MemberInclusion::Onboarding);
	let member = asset_keys().member(&entry).unwrap();
	bench.chain.best_state.members_of_other_instance.lock().insert(member);

	assert_eq!(proven(&bench, load), Proven::Nothing);
}
