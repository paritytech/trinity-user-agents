//! What the oracle proves about sent transactions (C2 invariant 2).

use super::{super::oracle::CoinageOracle, *};
use crate::{
	coinage::{
		chain::CoinageChain,
		ledger::{TokenId, mark_disclosed},
		testing::register_with_status,
		tokens::token_period_number,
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
		let (input, output) = (bench.wallet.coin(2), bench.fresh_coin(2));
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
	let mint = RecordAssets { inputs: Vec::new(), outputs: vec![coin] };
	register_with_status(&bench.wallet.db, 8, mint, status, failure);
	let paid = bench.fresh_coin(2);
	let payment = RecordAssets { inputs: vec![coin], outputs: vec![paid] };
	let record = bench.register(1, payment, until_deadline(Call::Transfer));
	let disclose = move |tx: &rusqlite::Transaction<'_>| mark_disclosed(tx, &[paid]);
	block_on(bench.wallet.db.write(disclose)).unwrap().unwrap();
	proven(&bench, record)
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
	TokenId { collection: PersonhoodCollection::People, period, slot: 0 }
}

/// An unload whose entry the finalized block still shows, sent with `token`.
fn sent_unload(token: UnloadToken) -> (Bench, DurableTxId, Asset) {
	let bench = Bench::new();
	let entry = bench.wallet.entry(ENTRY_EXPONENT, RING);
	bench.set_inclusion(entry, in_ring(RING, 1));
	let assets = RecordAssets { inputs: vec![entry], outputs: Vec::new() };
	let params = RecordParams { token, ..until_deadline(Call::UnloadToCoins) };
	let record = bench.register(1, assets, params);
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
	let exponents = [Exponent::new(ENTRY_EXPONENT).unwrap()];
	let allocate = move |tx: &rusqlite::Transaction<'_>| {
		ledger::allocate(tx, PurseId::MAIN, AssetKind::Entry, &exponents)
	};
	let entry = block_on(bench.wallet.db.write(allocate)).unwrap()[0];
	let assets = RecordAssets { inputs: Vec::new(), outputs: vec![entry] };
	let record = bench.register(1, assets, until_deadline(Call::Load([8; 32])));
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
/// have been unloaded before it left its ring (invariant 2).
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
