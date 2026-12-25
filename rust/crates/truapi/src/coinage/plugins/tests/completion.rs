//! What the oracle proves about sent transactions (C2 invariant 2).

use super::{super::oracle::CoinageOracle, *};
use crate::{
	chain::HashAndNumber,
	coinage::{ledger::TokenId, testing::register_with_status, tokens::token_period_number},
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

/// What the finalized block proves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proven {
	Completed,
	NotCompleted,
	Nothing,
}

fn proven(bench: &Bench, record: DurableTxId) -> Proven {
	let oracle = CoinageOracle::new(Arc::new(bench.deps()));
	let block = HashAndNumber { hash: H256([1; 32]), number: 10 };
	let heads = crate::chain::Heads { finalized: block, best: block };
	let entry = sent(record);
	let pass = block_on(oracle.open_pass(core::slice::from_ref(&entry), &heads)).ok().unwrap();
	let completed = pass.proven_completed(&entry, HeadKind::Finalized);
	let not_completed = pass.proven_not_completed(&entry, HeadKind::Finalized);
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

/// The peer's coin is absent and its claim was sent, so the block alone proves
/// nothing: the claim or the payer may have taken it.
fn sent_spend_of_a_coin_with_a_mint(status: &'static str, failure: Option<&'static str>) -> Proven {
	let bench = Bench::new();
	let coin = bench.fresh_coin(2);
	let mint = RecordAssets { inputs: Vec::new(), outputs: vec![coin] };
	register_with_status(&bench.wallet.db, 8, mint, status, failure);
	let recycle = RecordAssets { inputs: vec![coin], outputs: vec![bench.wallet.entry(2, RING)] };
	let record = bench.register(1, recycle, until_deadline(Call::Recycle));
	proven(&bench, record)
}

/// The spend of a coin whose mint was dropped by a reorganisation and then failed
/// for good can never have landed. Its blocks may be gone from every node, and
/// without this rule it would hold its other inputs for ever.
#[test]
fn a_sent_spend_whose_mint_failed_has_not_completed() {
	let of_failed_mint = sent_spend_of_a_coin_with_a_mint("FAILURE", Some("EXPIRED"));
	let of_open_mint = sent_spend_of_a_coin_with_a_mint("PENDING", None);

	assert_eq!(of_failed_mint, Proven::NotCompleted);
	assert_eq!(of_open_mint, Proven::Nothing);
}

fn token(period: u32) -> TokenId {
	TokenId { collection: PersonhoodCollection::People, period, slot: 0 }
}

/// An unload whose entry the finalized block still shows, sent with `token`.
fn sent_unload(token: UnloadToken) -> (Bench, DurableTxId) {
	let bench = Bench::new();
	let entry = bench.wallet.entry(ENTRY_EXPONENT, RING);
	bench.set_inclusion(entry, in_ring(RING, 1));
	let assets = RecordAssets { inputs: vec![entry], outputs: Vec::new() };
	let params = RecordParams { token, ..until_deadline(Call::UnloadToCoins) };
	let record = bench.register(1, assets, params);
	(bench, record)
}

/// The entry of an unload whose dispatch failed is still there, as if the unload
/// had never reached a block. Only the token tells the two apart.
#[test]
fn a_used_token_shows_a_failed_dispatch_so_nothing_is_claimed() {
	let current = token_period_number(NOW, &chain_params());
	let (bench, record) = sent_unload(UnloadToken::Picked(token(current)));
	assert_eq!(proven(&bench, record), Proven::NotCompleted);

	let alias = bench.person.token_alias(token(current));
	bench.chain.consumed_tokens.lock().insert((current, alias));
	assert_eq!(proven(&bench, record), Proven::Nothing);
}

/// The chain forgets which tokens of an old period were used, so an unused one
/// proves nothing.
#[test]
fn a_token_of_a_period_the_chain_forgot_proves_nothing() {
	let current = token_period_number(NOW, &chain_params());
	let (bench, record) = sent_unload(UnloadToken::Picked(token(current - 2)));
	assert_eq!(proven(&bench, record), Proven::Nothing);
}

/// The apps never stored the token of an unload, so an imported one names none.
/// If it proved nothing, an imported unload that expired would never end.
#[test]
fn an_imported_unload_is_judged_by_its_entry_alone() {
	let (bench, imported) = sent_unload(UnloadToken::Unknown);
	assert_eq!(proven(&bench, imported), Proven::NotCompleted);

	let (bench, without_attempt) = sent_unload(UnloadToken::NotPicked);
	assert_eq!(proven(&bench, without_attempt), Proven::Nothing);
}

/// An onboarding entry was never in a ring, so no unload can have consumed
/// it; a suspended one holds no ring index to read its alias under, and may
/// have been unloaded before it left its ring (invariant 2).
#[test]
fn only_an_onboarding_entry_proves_its_alias_is_not_unloaded() {
	let proven_at = |inclusion| {
		let (bench, record) = sent_unload(UnloadToken::Unknown);
		let view = bench.wallet.view();
		let entry = view.registrations().record(record).unwrap().assets.inputs[0];
		bench.set_inclusion(entry, inclusion);
		proven(&bench, record)
	};
	assert_eq!(proven_at(MemberInclusion::Onboarding), Proven::NotCompleted);
	assert_eq!(proven_at(MemberInclusion::Suspended), Proven::Nothing);
}
