use std::assert_matches;

use futures::executor::block_on;
use subxt::utils::AccountId32;

use super::{export::derive_exported_coins, *};
use crate::{
	coinage::{
		Asset, Exponent, PeerCoin, PolicyValues, PrivacyPolicy, PrivacyPreset, PrivacyThresholds,
		RecycleAge, Snapshot,
		classification::{AssetClass, CoinClass, classify_purse},
		ledger::{
			self, AssetRecord, CoinRead, Disclosure, EntryOnChain, EntryRead, ReadFailed,
			total_value,
		},
		operation::{self, OpKind},
		planning::LARGEST_TOP_UP_CENTS,
		record_params::{Call, RecordParams},
		selection::Selection,
		testing::{
			NOW, ScriptedQuotaSource, TestWallet, chain_params, entry_in_ring, hold_coin,
			hold_entry, mint, observe_coin, peer_coin, present_coin, quota_at,
			register_with_status, spend, unbuilt_engine,
		},
		tokens::UnloadQuota,
	},
	durable::DurableTxStatus,
};

const ENTROPY: [u8; 16] = [3; 16];

fn key(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

fn quota_now(free: u32) -> UnloadQuota {
	quota_at(NOW, free)
}

/// A tracker that has already read the first of `answers`. A read that is not scripted
/// panics.
fn tracker_after_first_read(
	answers: impl IntoIterator<Item = Result<UnloadQuota, ReadFailed>>,
) -> UnloadQuotaTracker {
	let tracker = UnloadQuotaTracker::new(ScriptedQuotaSource::new(answers));
	block_on(tracker.current_quota(NOW, &chain_params()));
	tracker
}

/// Runs `run` on a start context over `wallet` with the free tokens that `quota_tracker`
/// knows.
fn with_context<Output>(
	wallet: &TestWallet,
	quota_tracker: UnloadQuotaTracker,
	run: impl AsyncFnOnce(&StartContext<'_>) -> Output,
) -> Output {
	let engine = unbuilt_engine(wallet.db.clone());
	let context = StartContext {
		store: &wallet.db,
		engine: &engine,
		quota_tracker: &quota_tracker,
		params: &chain_params(),
		entropy: &ENTROPY,
	};
	block_on(run(&context))
}

/// Records the operation `key`, unless it is recorded already, and returns how far it has got.
fn record_operation(wallet: &TestWallet, key: &OpKey) -> OperationProgress {
	let recorded = key.clone();
	let begin = wallet.db.write(move |tx| {
		operation::begin(tx, &recorded, OpKind::Export, &[]).expect("the key is new");
		Ok(())
	});
	block_on(begin).unwrap();
	let view = wallet.view();
	OperationProgress::in_view(view.operation(key).unwrap(), &view)
}

/// Starts `request` as a step of the operation `key`, while 20 unload tokens are free.
fn start_step(
	wallet: &TestWallet,
	key: &OpKey,
	request: StartRequest,
) -> Result<StartedOperation, StartError> {
	let tracker = tracker_after_first_read([Ok(quota_now(20))]);
	let planned_on = record_operation(wallet, key);
	with_context(wallet, tracker, async |context| {
		start_next_step(context, &planned_on, Retry::Until(NOW + 60), request, NOW).await
	})
}

/// Starts the new operation `key` with `request`, while 20 unload tokens are free.
fn start_operation(
	wallet: &TestWallet,
	key: &OpKey,
	request: StartRequest,
) -> Result<StartOutcome, StartError> {
	let tracker = tracker_after_first_read([Ok(quota_now(20))]);
	start_operation_with_tokens(wallet, tracker, key, request)
}

/// Starts the new operation `key` with `request`, with the free tokens that
/// `quota_tracker` knows.
fn start_operation_with_tokens(
	wallet: &TestWallet,
	quota_tracker: UnloadQuotaTracker,
	key: &OpKey,
	request: StartRequest,
) -> Result<StartOutcome, StartError> {
	let operation = NewOperation { kind: OpKind::Export, arguments: Vec::new() };
	with_context(wallet, quota_tracker, async |context| {
		start_new_operation(context, key, operation, Retry::Never, request, NOW).await
	})
}

/// Whether the user is asked before `request` starts, while `free_tokens` are free.
fn is_confirmation_needed(view: &Snapshot, request: &StartRequest, free_tokens: u32) -> bool {
	let (params, quota) = (chain_params(), quota_now(free_tokens));
	let facts = WalletFacts { view, quota: Some(&quota), now: NOW, params: &params };
	needs_confirmation(facts, request)
}

fn payment(amount: u64, to: SpendDestination) -> SpendRequest {
	SpendRequest {
		from: PurseId::MAIN,
		amount,
		to,
		kind: SpendKind::User,
		held_back_confirmed: false,
	}
}

fn pay(amount: u64, to: SpendDestination) -> StartRequest {
	StartRequest::SelectInputs(payment(amount, to))
}

/// The payment of [`pay`] after the user confirmed that it may take held-back
/// value.
fn confirmed_pay(amount: u64, to: SpendDestination) -> StartRequest {
	StartRequest::SelectInputs(SpendRequest { held_back_confirmed: true, ..payment(amount, to) })
}

#[test]
fn a_spend_registers_its_transactions_holding_their_inputs() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.add_coin(5);
	let registered =
		start_step(&wallet, &key(1), pay(27, SpendDestination::Purse(PurseId(4)))).unwrap();
	assert_eq!(registered.transactions.len(), 1, "one split of the 32 cent coin");
	let view = wallet.view();
	let record = view.registrations().record(registered.transactions[0]).unwrap();
	assert_eq!(record.assets.inputs, [coin]);
	assert_eq!(record.state.status, DurableTxStatus::PendingSubmission);
	assert_eq!(record.params(), Some(RecordParams::unbuilt(Call::Split, Retry::Until(NOW + 60))));
	let (params, quota) = (chain_params(), quota_now(20));
	let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
	let assets = classify_purse(facts, PurseId::MAIN);
	let paid = assets.iter().find(|asset| asset.record().asset == coin).unwrap();
	assert_eq!(*paid.class(), AssetClass::Coin(CoinClass::InUse(key(1))));
	let delivered: u64 = record
		.assets
		.outputs
		.iter()
		.filter(|output| output.purse() == Some(PurseId(4)))
		.map(|output| view.asset(output).unwrap().exponent.value())
		.sum();
	assert_eq!(delivered, 27);
}

#[test]
fn an_export_hands_out_its_coins_with_their_secrets_and_marks_them() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let four = wallet.add_coin(2);
	let two = wallet.add_coin(1);
	wallet.add_coin(4);
	let registered = start_step(&wallet, &key(1), pay(6, SpendDestination::Export)).unwrap();
	let total: u64 = registered.exported.iter().map(|coin| coin.exponent.value()).sum();
	assert_eq!(total, 6);
	assert!(registered.transactions.is_empty(), "coins already in shape need no transaction");
	let view = wallet.view();
	assert_eq!(view.disclosure(&four), Some(Disclosure::Uncommitted));
	assert_eq!(view.disclosure(&two), Some(Disclosure::Uncommitted));
	for coin in &registered.exported {
		let secret = schnorrkel::SecretKey::from_bytes(coin.secret.as_bytes()).unwrap();
		assert_eq!(secret.to_public().to_bytes(), coin.account.0);
	}
}

#[test]
fn a_start_that_cannot_be_covered_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(1);
	let refused = start_step(&wallet, &key(1), pay(3, SpendDestination::Purse(PurseId(4))));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 2 })));
	assert_eq!(wallet.view().registrations().records().count(), 0);
}

#[test]
fn an_input_a_caller_chose_is_refused_once_another_registration_took_it() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.add_coin(3);
	let recycle = || {
		StartRequest::InputsChosen(PlanInput::Recycle { coins: vec![coin], into: PurseId::MAIN })
	};
	assert!(start_step(&wallet, &key(1), recycle()).is_ok());
	assert!(
		matches!(start_step(&wallet, &key(2), recycle()), Err(StartError::InputTaken(taken)) if taken == coin)
	);
}

/// *Balanced*, but every coin is due for recycling.
fn recycles_every_coin() -> PrivacyPolicy {
	let balanced = PrivacyPreset::Balanced.policy(&PrivacyThresholds::default());
	let values = PolicyValues {
		recycle_at: RecycleAge::Age(0),
		max_unavailable_share: 100,
		..balanced.values().clone()
	};
	PrivacyPolicy::new(values).unwrap()
}

#[test]
fn held_back_value_needs_the_users_confirmation_under_balanced() {
	let wallet = TestWallet::new(recycles_every_coin());
	wallet.add_coin(3);
	let view = wallet.view();
	let request = pay(8, SpendDestination::Purse(PurseId(4)));
	assert!(is_confirmation_needed(&view, &request, 20), "the only coin is due for recycling");
	let unconfirmed = start_step(&wallet, &key(1), request);
	assert!(matches!(unconfirmed, Err(StartError::NeedsConfirmation)), "{unconfirmed:?}");
	let confirmed = confirmed_pay(8, SpendDestination::Purse(PurseId(4)));
	assert!(!is_confirmation_needed(&view, &confirmed, 20));
	assert!(
		start_step(&wallet, &key(1), confirmed).is_ok(),
		"confirmed, it spends the held-back coin"
	);
}

/// A voucher of 8 cents that no readiness rule holds for yet. Its key was seen
/// included a little before [`NOW`], among 8 members, which takes ten minutes.
fn hold_waiting_voucher(wallet: &TestWallet) {
	let entry = EntryOnChain { unloaded: Some(2), ..entry_in_ring(0) };
	hold_entry(&wallet.db, 3, EntryRead::Included(entry), NOW - 100);
}

/// On *Balanced* the user can give up the privacy that a voucher is still
/// gaining, but only after a confirmation. On *Most private* nobody can.
#[test]
fn a_voucher_inside_its_waiting_time_is_spent_only_as_the_setting_allows() {
	let spend = |preset: PrivacyPreset, request: StartRequest| {
		let wallet = TestWallet::new(preset.policy(&PrivacyThresholds::default()));
		hold_waiting_voucher(&wallet);
		start_step(&wallet, &key(1), request)
	};
	let to = SpendDestination::Purse(PurseId(4));

	let unconfirmed = spend(PrivacyPreset::Balanced, pay(8, to));
	assert!(matches!(unconfirmed, Err(StartError::NeedsConfirmation)), "{unconfirmed:?}");
	let confirmed = spend(PrivacyPreset::Balanced, confirmed_pay(8, to));
	assert!(confirmed.is_ok(), "{confirmed:?}");
	let most_private = spend(PrivacyPreset::MostPrivate, confirmed_pay(8, to));
	assert!(matches!(most_private, Err(StartError::InsufficientFunds { .. })), "{most_private:?}");
}

/// Someone who chose the most privacy does not want a product to lead them into
/// giving it up. So the user is not even asked, and a confirmation changes nothing.
#[test]
fn a_product_cannot_start_a_spend_of_held_back_value_on_most_private() {
	let wallet = TestWallet::new(PrivacyPreset::MostPrivate.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let to = SpendDestination::Purse(PurseId(4));

	let unconfirmed = SpendRequest { kind: SpendKind::Product, ..payment(8, to) };
	assert!(!is_confirmation_needed(&wallet.view(), &StartRequest::SelectInputs(unconfirmed), 20));
	let confirmed = SpendRequest { held_back_confirmed: true, ..unconfirmed };
	let refused = start_step(&wallet, &key(1), StartRequest::SelectInputs(confirmed));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 0 })), "{refused:?}");
}

/// Nobody knows when change that is still being minted can be spent, so the user can
/// decide not to wait for it.
#[test]
fn held_back_value_is_offered_while_change_is_still_being_minted() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let change = hold_coin(&wallet.db, 5, CoinRead::Absent, NOW - 100);
	register_with_status(&wallet.db, 9, mint(change), "PENDING", None);

	let request = pay(8, SpendDestination::Purse(PurseId(4)));

	assert!(is_confirmation_needed(&wallet.view(), &request, 20));
}

/// The apps tell the user that the free transfers of the day are used up. With
/// the wrong reason they would say that the money is missing, and a confirmation
/// would lead to a second refusal.
#[test]
fn a_payment_from_waiting_vouchers_without_a_free_token_names_the_token() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let request = pay(8, SpendDestination::Purse(PurseId(4)));

	assert!(!is_confirmation_needed(&wallet.view(), &request, 0));
	let no_token = tracker_after_first_read([Ok(quota_now(0)), Ok(quota_now(0))]);
	let refused = start_operation_with_tokens(&wallet, no_token, &key(1), request);
	assert!(matches!(refused, Err(StartError::NoUnloadToken)), "{refused:?}");
}

/// An app that stopped between the start and its own bookkeeping starts the
/// payment again with the same key. A second set of transactions would pay
/// twice.
#[test]
fn a_repeated_start_of_an_operation_registers_nothing_more() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(5);
	wallet.add_coin(5);
	let payment = || pay(27, SpendDestination::Export);
	let first = start_operation(&wallet, &key(1), payment()).unwrap();
	assert!(matches!(first, StartOutcome::New(_)), "{first:?}");
	let after_first = wallet.view();

	let second = start_operation(&wallet, &key(1), payment()).unwrap();

	assert_eq!(second, StartOutcome::Existing);
	assert_eq!(wallet.view(), after_first);
}

/// A product chooses the amount of a top-up. Dividing the largest number into
/// entries would exhaust the memory of the device and stop the app.
#[test]
fn a_top_up_above_the_largest_one_is_refused_and_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let before = wallet.view();
	let top_up = |amount| {
		let load = PlanInput::TopUp { from: AccountId32([7; 32]), amount, into: PurseId::MAIN };
		start_operation(&wallet, &key(1), StartRequest::InputsChosen(load))
	};

	for amount in [LARGEST_TOP_UP_CENTS + 1, u64::MAX] {
		let refused = top_up(amount).expect_err("the amount is above the largest top-up");
		assert_eq!(
			refused.to_string(),
			format!("a top-up of {amount} cents is above the largest one of 100000000 cents")
		);
	}
	assert_eq!(wallet.view(), before);
	assert!(top_up(1).is_ok(), "a small top-up starts under the same key");
}

/// The payee gets the keys of an export's coins once. If a key could not be
/// derived after the commit, the coins would be marked as handed out, and nobody
/// would have their keys.
#[test]
fn an_export_whose_keys_cannot_be_derived_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(2);
	let planned_on = record_operation(&wallet, &key(1));
	let before = wallet.view();

	let export = pay(4, SpendDestination::Export);
	let tracker = tracker_after_first_read([Ok(quota_now(20))]);
	let refused = with_context(&wallet, tracker, async |context| {
		let no_phrase = StartContext { entropy: &[3; 15], ..*context };
		start_next_step(&no_phrase, &planned_on, Retry::Never, export, NOW).await
	});

	assert!(matches!(refused, Err(StartError::InvalidEntropy(_))), "{refused:?}");
	assert_eq!(wallet.view(), before);
}

/// Each accepted unload uses one of the day's free tokens. Without this check a
/// second payment would hold its coins and vouchers until its deadline, and
/// never be built.
#[test]
fn a_send_with_too_few_tokens_is_refused_and_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let earlier_send = spend(wallet.add_entry(2, 0));
	register_with_status(&wallet.db, 9, earlier_send, "PENDING_SUBMISSION", None);
	let coin = wallet.add_coin(1);
	let voucher = wallet.add_entry(3, 0);
	let before = wallet.view();
	let one_token = || tracker_after_first_read([Ok(quota_now(1)), Ok(quota_now(1))]);

	let payment = pay(10, SpendDestination::Export);
	let selected = start_operation_with_tokens(&wallet, one_token(), &key(1), payment);
	assert!(matches!(selected, Err(StartError::NoUnloadToken)), "{selected:?}");
	assert_eq!(wallet.view(), before);

	let outputs = vec![exponent(1), exponent(3)];
	let selection = Selection::of_whole_assets(PurseId::MAIN, vec![coin, voucher], outputs);
	let chosen = PlanInput::Spend { selection, to: Destination::Export };
	let given = start_operation_with_tokens(
		&wallet,
		one_token(),
		&key(2),
		StartRequest::InputsChosen(chosen),
	);
	assert!(matches!(given, Err(StartError::NoUnloadToken)), "{given:?}");
	assert_eq!(wallet.view(), before);
}

/// The user became a member of People a minute ago. The kept quota still shows the few
/// tokens of a member of LitePeople, all of them used.
#[test]
fn a_payment_starts_when_a_second_read_shows_enough_tokens() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(3, 0);
	let source = ScriptedQuotaSource::new([Ok(quota_now(0)), Ok(quota_now(20))]);
	let tracker = UnloadQuotaTracker::new(source.clone());
	block_on(tracker.current_quota(NOW, &chain_params()));

	let payment = pay(8, SpendDestination::Export);
	let started = start_operation_with_tokens(&wallet, tracker, &key(1), payment);

	assert!(matches!(started, Ok(StartOutcome::New(_))), "{started:?}");
	assert_eq!(source.reads().len(), 2);
}

/// After a restart without a connection nobody knows how many tokens are free. Both apps
/// accept such a payment, and it waits until its unload can be built.
#[test]
fn a_payment_from_vouchers_starts_while_the_tokens_cannot_be_read() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let voucher = wallet.add_entry(3, 0);
	let tracker = tracker_after_first_read([Err(ReadFailed)]);

	let payment = pay(8, SpendDestination::Export);
	start_operation_with_tokens(&wallet, tracker, &key(1), payment).unwrap();

	let view = wallet.view();
	let record = view.registrations().records().next().unwrap();
	assert_eq!(record.assets.inputs, [voucher]);
	assert_eq!(record.state.status, DurableTxStatus::PendingSubmission);
}

/// A read takes up to ten seconds without a connection. The payment is not stored
/// meanwhile, so it would be lost when the user closes the app. Nothing may read here.
#[test]
fn a_start_does_not_wait_for_the_tokens_while_they_are_not_known() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(2);
	wallet.add_entry(3, 0);
	let start_without_reads = |id, request| {
		let tracker = UnloadQuotaTracker::new(ScriptedQuotaSource::new([]));
		start_operation_with_tokens(&wallet, tracker, &key(id), request).unwrap()
	};
	let from_coins = pay(4, SpendDestination::Export);
	let from_vouchers = pay(8, SpendDestination::Export);
	let import = PlanInput::Import { coins: vec![peer_coin(8)], into: PurseId::MAIN };

	assert_matches!(start_without_reads(1, from_coins.clone()), StartOutcome::New(_));
	assert_matches!(start_without_reads(2, from_vouchers), StartOutcome::New(_));
	let import = StartRequest::InputsChosen(import);
	assert_matches!(start_without_reads(3, import), StartOutcome::New(_));
	assert_eq!(start_without_reads(1, from_coins), StartOutcome::Existing);
}

/// Few free tokens stop the recycling, and the coin that was due for it can be spent.
/// So a start that finds too little money has to know how many tokens are free.
#[test]
fn a_start_that_finds_too_little_value_reads_the_unknown_tokens() {
	let start_with_due_coin = |spend: SpendRequest| {
		let wallet = TestWallet::new(recycles_every_coin());
		wallet.add_coin(3);
		let tracker = UnloadQuotaTracker::new(ScriptedQuotaSource::new([Ok(quota_now(0))]));
		let request = StartRequest::SelectInputs(spend);
		start_operation_with_tokens(&wallet, tracker, &key(1), request)
	};
	let payment = payment(8, SpendDestination::Export);
	let to = SpendDestination::Purse(PurseId(4));
	let purse_move = SpendRequest { kind: SpendKind::PurseMove, to, ..payment };

	assert_matches!(start_with_due_coin(payment), Ok(StartOutcome::New(_)));
	assert_matches!(start_with_due_coin(purse_move), Ok(StartOutcome::New(_)));
}

/// The question came first, and the answer was no, because a coin covered the amount.
/// Then another payment took the coin. The app has to ask now, and not to say that the
/// money is missing.
#[test]
fn a_payment_asks_for_the_confirmation_when_another_one_took_its_coin() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	wallet.add_coin(3);
	hold_waiting_voucher(&wallet);
	let payment = || pay(8, SpendDestination::Export);
	assert!(!is_confirmation_needed(&wallet.view(), &payment(), 20));
	start_step(&wallet, &key(1), payment()).unwrap();

	assert_matches!(start_step(&wallet, &key(2), payment()), Err(StartError::NeedsConfirmation));
}

/// The value of the coins in `assets`.
fn value_of(assets: &[Asset], view: &Snapshot) -> u64 {
	total_value(assets.iter().filter_map(|asset| view.asset(asset)))
}

fn accounts_of(coins: &[ExportedCoin]) -> Vec<[u8; 32]> {
	coins.iter().map(|coin| coin.account.0).collect()
}

/// The payee gets the key of each coin that the payment creates for them. Without a key
/// the money would be lost, and with the key of the change they would get too much.
#[test]
fn an_export_hands_out_the_coins_it_creates_and_keeps_the_change() {
	let export_27_cents = |wallet: &TestWallet| {
		let payment = pay(27, SpendDestination::Export);
		let started = start_operation(wallet, &key(1), payment).unwrap();
		let StartOutcome::New(started) = started else { panic!("the payment is new") };
		let view = wallet.view();
		let record = view.registrations().record(started.transactions[0]).unwrap();
		let (exported, change): (Vec<Asset>, Vec<Asset>) = record
			.assets
			.outputs
			.iter()
			.copied()
			.partition(|output| view.disclosure(output).is_some());
		assert_eq!(value_of(&exported, &view), 27);
		assert_eq!(value_of(&change, &view), 5);
		let coins = exported.iter().filter_map(|coin| view.asset(coin)).copied();
		let coins: Vec<AssetRecord> = coins.collect();
		let expected = derive_exported_coins(&ENTROPY, &coins).unwrap();
		assert_eq!(accounts_of(&started.exported), accounts_of(&expected));
		let operation = view.operation(&key(1)).unwrap();
		assert_eq!(operation.exported, coins, "a repeated export returns the coins from here");
	};
	let with_coin = TestWallet::new(PrivacyPolicy::fastest());
	with_coin.add_coin(5);
	let with_voucher = TestWallet::new(PrivacyPolicy::fastest());
	with_voucher.add_entry(5, 0);

	export_27_cents(&with_coin);
	export_27_cents(&with_voucher);
}

/// Nobody but the payee may spend a coin that was handed out. A reclaim is the only
/// exception, and without it no payment could be taken back.
#[test]
fn only_a_reclaim_takes_a_coin_back_that_was_handed_out() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.add_coin(2);
	start_step(&wallet, &key(1), pay(4, SpendDestination::Export)).unwrap();
	block_on(wallet.db.write(move |tx| ledger::commit_marks(tx, &[coin]))).unwrap();
	let (coins, into) = (vec![coin], PurseId::MAIN);
	let recycling = PlanInput::Recycle { coins: coins.clone(), into };
	let reclaim = PlanInput::Reclaim { coins, into };

	let refused = start_step(&wallet, &key(2), StartRequest::InputsChosen(recycling));
	assert_matches!(refused, Err(StartError::InputDisclosed(disclosed)) if disclosed == coin);
	let started = start_step(&wallet, &key(3), StartRequest::InputsChosen(reclaim)).unwrap();
	let view = wallet.view();
	let record = view.registrations().record(started.transactions[0]).unwrap();
	assert_eq!(record.assets.inputs, [coin]);
}

/// The key of a payment names one payment. An app that uses it for another one by
/// mistake must not get the answer that the second one was sent.
#[test]
fn a_key_that_names_another_operation_is_refused() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(2);
	let start_with_arguments = |arguments: Vec<u8>| {
		let operation = NewOperation { kind: OpKind::Export, arguments };
		let tracker = tracker_after_first_read([Ok(quota_now(20))]);
		let request = pay(4, SpendDestination::Export);
		with_context(&wallet, tracker, async |context| {
			start_new_operation(context, &key(1), operation, Retry::Never, request, NOW).await
		})
	};
	start_with_arguments(vec![1]).unwrap();
	let after_first = wallet.view();

	assert_matches!(start_with_arguments(vec![2]), Err(StartError::KeyReused));
	assert_eq!(wallet.view(), after_first);
}

/// Without a transaction the operation would never get an end.
#[test]
fn a_request_without_anything_to_do_is_refused_and_records_no_operation() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(1);
	let nothing = start_operation(&wallet, &key(1), pay(0, SpendDestination::Export));
	assert!(matches!(nothing, Err(StartError::EmptyRequest)), "{nothing:?}");

	let no_coins = PlanInput::Import { coins: Vec::new(), into: PurseId::MAIN };
	let no_coins = start_operation(&wallet, &key(1), StartRequest::InputsChosen(no_coins));
	assert!(matches!(no_coins, Err(StartError::EmptyRequest)), "{no_coins:?}");
	assert_eq!(wallet.view().operations().count(), 0);
}

/// The policy only says what the user and a product may do. A move between purses is
/// asked for by neither, so it never gives up privacy.
#[test]
fn a_move_between_purses_never_takes_held_back_value() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let to = SpendDestination::Purse(PurseId(4));
	let purse_move =
		SpendRequest { kind: SpendKind::PurseMove, held_back_confirmed: true, ..payment(8, to) };
	let refused = start_step(&wallet, &key(1), StartRequest::SelectInputs(purse_move));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 0 })), "{refused:?}");
}

/// The user pays another account of the same wallet, for example to try payments out. The
/// coin has a disclosure mark as our own coin, and the import names it as a peer's.
#[test]
fn a_coin_that_this_wallet_handed_out_can_be_claimed_in_the_same_wallet() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let own_coin = wallet.add_coin(2);
	let export = pay(4, SpendDestination::Export);
	let exported = start_step(&wallet, &key(1), export).unwrap().exported;
	block_on(wallet.db.write(move |tx| ledger::commit_marks(tx, &[own_coin]))).unwrap();
	let handed_out = PeerCoin::try_from(exported[0].secret.clone()).unwrap();
	let as_peer_coin = Asset::PeerCoin(exported[0].account.0);
	observe_coin(&wallet.db, as_peer_coin, present_coin(2, 0, None), NOW);

	let import = PlanInput::Import { coins: vec![handed_out], into: PurseId::MAIN };
	let claimed = start_step(&wallet, &key(2), StartRequest::InputsChosen(import)).unwrap();

	let view = wallet.view();
	assert_eq!(view.disclosure(&own_coin), Some(Disclosure::Committed { claimed_at: None }));
	let claim = view.registrations().record(claimed.transactions[0]).unwrap();
	assert_eq!(claim.assets.inputs, [as_peer_coin]);
	let received = view.asset(&claim.assets.outputs[0]).unwrap();
	assert_eq!(received.exponent, exponent(2));
}

/// A claim whose coin no block has shown counts nothing. A guessed value would show in
/// the balance and could stay there.
#[test]
fn a_claim_of_an_unseen_coin_adds_no_value() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let import = PlanInput::Import { coins: vec![peer_coin(8)], into: PurseId::MAIN };
	start_step(&wallet, &key(1), StartRequest::InputsChosen(import)).unwrap();
	assert_eq!(wallet.view().assets(PurseId::MAIN).count(), 0);
}

/// The key of an import's coin is needed when its claim is built, which can be
/// days later. Two claims of one coin each keep their own.
#[test]
fn an_import_keeps_the_keys_of_its_coins_under_its_operation() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = peer_coin(8);
	let account = coin.account();
	let import = PlanInput::Import { coins: vec![coin.clone()], into: PurseId::MAIN };
	start_step(&wallet, &key(1), StartRequest::InputsChosen(import)).unwrap();
	let stored = |operation: u8| {
		block_on(
			wallet
				.db
				.read(move |conn| ledger::read_peer_secret(conn, &key(operation), &account)),
		)
	};
	assert_eq!(stored(1).unwrap(), Some(coin.secret().clone()));
	assert_eq!(stored(2).unwrap(), None);
}

fn exponent(raw: u8) -> Exponent {
	Exponent::new(raw).unwrap()
}
