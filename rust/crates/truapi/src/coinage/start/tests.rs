use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PeerCoin, PolicyValues, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, RecycleAge,
		Snapshot,
		classification::{AssetClass, CoinClass, classify_purse},
		ledger::{self, CoinRead, Disclosure, EntryOnChain, EntryRead, ReadFailed},
		planning::LARGEST_LOAD,
		record_params::{Call, RecordParams},
		registration::RegisterError,
		selection::Selection,
		testing::{
			NOW, ScriptedQuotaSource, TestWallet, chain_params, entry_in_ring, hold_coin,
			hold_entry, mint, observe_coin, peer_coin, present_coin, register_with_status, spend,
			unbuilt_engine, unused_quota,
		},
		tokens::token_period_number,
	},
	durable::DurableTxStatus,
};

const ENTROPY: [u8; 16] = [3; 16];

fn key(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

/// A quota of the period of [`NOW`] with `free` tokens, none of them used.
fn quota_now(free: u32) -> UnloadQuota {
	UnloadQuota { period: token_period_number(NOW, &chain_params()), ..unused_quota(free) }
}

/// Runs `run` on a start context over `wallet` whose chain gives `source`'s answers.
fn with_context<Output>(
	wallet: &TestWallet,
	source: Arc<ScriptedQuotaSource>,
	run: impl AsyncFnOnce(&StartContext<'_>) -> Output,
) -> Output {
	let engine = unbuilt_engine(wallet.db.clone());
	let quota_tracker = UnloadQuotaTracker::new(source);
	let context = StartContext {
		engine: &engine,
		quota_tracker: &quota_tracker,
		params: &chain_params(),
		entropy: &ENTROPY,
	};
	block_on(run(&context))
}

/// Starts `request` as a step of the operation `key`, while 20 unload tokens are free.
fn started(wallet: &TestWallet, key: &OpKey, request: Request) -> Result<Registered, StartError> {
	let source = ScriptedQuotaSource::new([Ok(quota_now(20))]);
	with_context(wallet, source, async |context| {
		start(context, key, Retry::Until(NOW + 60), request, NOW).await
	})
}

/// Begins the operation `key` with `request`, while 20 unload tokens are free.
fn begun(wallet: &TestWallet, key: &OpKey, request: Request) -> Result<StartOutcome, StartError> {
	begun_with_quota(wallet, ScriptedQuotaSource::new([Ok(quota_now(20))]), key, request)
}

/// Begins the operation `key` with `request`, while `source` answers how many tokens are
/// free.
fn begun_with_quota(
	wallet: &TestWallet,
	source: Arc<ScriptedQuotaSource>,
	key: &OpKey,
	request: Request,
) -> Result<StartOutcome, StartError> {
	let operation = NewOperation { kind: OpKind::Export, arguments: Vec::new() };
	with_context(wallet, source, async |context| {
		begin_and_start(context, key, operation, Retry::Never, request, NOW).await
	})
}

/// Whether the user is asked before `request` starts, while `free_tokens` are free.
fn is_confirmation_needed(view: &Snapshot, request: &Request, free_tokens: u32) -> bool {
	let (params, quota) = (chain_params(), quota_now(free_tokens));
	let facts = WalletFacts { view, quota: Some(&quota), now: NOW, params: &params };
	needs_confirmation(facts, request)
}

fn payment(amount: u64, to: Destination) -> SpendRequest {
	SpendRequest { from: PurseId::MAIN, amount, to, kind: SpendKind::User, confirmed: false }
}

fn pay(amount: u64, to: Destination) -> Request {
	Request::Select(payment(amount, to))
}

/// The payment of [`pay`] after the user confirmed that it may take held-back
/// value.
fn confirmed_pay(amount: u64, to: Destination) -> Request {
	Request::Select(SpendRequest { confirmed: true, ..payment(amount, to) })
}

#[test]
fn a_spend_registers_its_transactions_holding_their_inputs() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(5);
	let registered = started(&wallet, &key(1), pay(27, Destination::Purse(PurseId(4)))).unwrap();
	assert_eq!(registered.records.len(), 1, "one split of the 32 cent coin");
	let view = wallet.view();
	let record = view.registrations().record(registered.records[0]).unwrap();
	assert_eq!(record.assets.inputs, [coin]);
	assert_eq!(record.state.status, DurableTxStatus::PendingSubmission);
	assert_eq!(record.params(), Some(RecordParams::unbuilt(Call::Split, Retry::Until(NOW + 60))));
	let (params, quota) = (chain_params(), quota_now(20));
	let facts = WalletFacts { view: &view, quota: Some(&quota), now: NOW, params: &params };
	let assets = classify_purse(facts, PurseId::MAIN);
	let paid = assets.iter().find(|asset| asset.record.asset == coin).unwrap();
	assert_eq!(paid.state.class, AssetClass::Coin(CoinClass::InUse(key(1))));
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
	let four = wallet.coin(2);
	let two = wallet.coin(1);
	wallet.coin(4);
	let registered = started(&wallet, &key(1), pay(6, Destination::Export(PurseId::MAIN))).unwrap();
	let total: u64 = registered.exported.iter().map(|coin| coin.exponent.value()).sum();
	assert_eq!(total, 6);
	assert!(registered.records.is_empty(), "coins already in shape need no transaction");
	let view = wallet.view();
	assert_eq!(view.disclosure(&four), Some(Disclosure::Uncommitted));
	assert_eq!(view.disclosure(&two), Some(Disclosure::Uncommitted));
	for coin in &registered.exported {
		let secret = schnorrkel::SecretKey::from_bytes(coin.secret.as_bytes()).unwrap();
		assert_eq!(secret.to_public().to_bytes(), coin.account);
	}
}

#[test]
fn a_start_that_cannot_be_covered_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(1);
	let refused = started(&wallet, &key(1), pay(3, Destination::Purse(PurseId(4))));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 2 })));
	assert_eq!(wallet.view().registrations().records().count(), 0);
}

#[test]
fn an_input_a_caller_chose_is_refused_once_another_registration_took_it() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let coin = wallet.coin(3);
	let recycle = || Request::Given(PlanInput::Recycle { coins: vec![coin], into: PurseId::MAIN });
	assert!(started(&wallet, &key(1), recycle()).is_ok());
	assert!(
		matches!(started(&wallet, &key(2), recycle()), Err(StartError::Refused(RegisterError::InputTaken(taken))) if taken == coin)
	);
}

#[test]
fn held_back_value_needs_the_users_confirmation_under_balanced() {
	let balanced = PrivacyPreset::Balanced.policy(&PrivacyThresholds::default());
	let recycles_at_once = PolicyValues {
		recycle_at: RecycleAge::Age(0),
		max_unavailable_share: 100,
		..balanced.values().clone()
	};
	let wallet = TestWallet::new(PrivacyPolicy::new(recycles_at_once).unwrap());
	wallet.coin(3);
	let view = wallet.view();
	let request = pay(8, Destination::Purse(PurseId(4)));
	assert!(is_confirmation_needed(&view, &request, 20), "the only coin is due for recycling");
	let unconfirmed = started(&wallet, &key(1), request);
	assert!(
		matches!(unconfirmed, Err(StartError::InsufficientFunds { available: 0 })),
		"{unconfirmed:?}"
	);
	let confirmed = confirmed_pay(8, Destination::Purse(PurseId(4)));
	assert!(!is_confirmation_needed(&view, &confirmed, 20));
	assert!(
		started(&wallet, &key(1), confirmed).is_ok(),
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
	let spend = |preset: PrivacyPreset, request: Request| {
		let wallet = TestWallet::new(preset.policy(&PrivacyThresholds::default()));
		hold_waiting_voucher(&wallet);
		started(&wallet, &key(1), request)
	};
	let to = Destination::Purse(PurseId(4));

	let unconfirmed = spend(PrivacyPreset::Balanced, pay(8, to));
	assert!(matches!(unconfirmed, Err(StartError::InsufficientFunds { .. })), "{unconfirmed:?}");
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
	let to = Destination::Purse(PurseId(4));

	let unconfirmed = SpendRequest { kind: SpendKind::Product, ..payment(8, to) };
	assert!(!is_confirmation_needed(&wallet.view(), &Request::Select(unconfirmed), 20));
	let confirmed = SpendRequest { confirmed: true, ..unconfirmed };
	let refused = started(&wallet, &key(1), Request::Select(confirmed));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 0 })), "{refused:?}");
}

/// Both shipped wallets offer held-back value whenever the ready value does not
/// cover the amount. They do not wait for change that is still being minted.
#[test]
fn held_back_value_is_offered_while_change_is_still_being_minted() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let change = hold_coin(&wallet.db, 5, CoinRead::Absent, NOW - 100);
	register_with_status(&wallet.db, 9, mint(change), "PENDING", None);

	let request = pay(8, Destination::Purse(PurseId(4)));

	assert!(is_confirmation_needed(&wallet.view(), &request, 20));
}

/// The apps tell the user that the free transfers of the day are used up. With
/// the wrong reason they would say that the money is missing, and a confirmation
/// would lead to a second refusal.
#[test]
fn a_payment_from_waiting_vouchers_without_a_free_token_names_the_token() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let request = pay(8, Destination::Purse(PurseId(4)));

	assert!(!is_confirmation_needed(&wallet.view(), &request, 0));
	let no_token = ScriptedQuotaSource::new([Ok(quota_now(0)), Ok(quota_now(0))]);
	let refused = begun_with_quota(&wallet, no_token, &key(1), request);
	assert!(matches!(refused, Err(StartError::NoUnloadToken)), "{refused:?}");
}

/// An app that stopped between the start and its own bookkeeping starts the
/// payment again with the same key. A second set of transactions would pay
/// twice.
#[test]
fn a_repeated_start_of_an_operation_registers_nothing_more() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(5);
	wallet.coin(5);
	let payment = || pay(27, Destination::Export(PurseId::MAIN));
	let first = begun(&wallet, &key(1), payment()).unwrap();
	assert!(matches!(first, StartOutcome::New(_)), "{first:?}");
	let after_first = wallet.view();

	let second = begun(&wallet, &key(1), payment()).unwrap();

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
		let load = PlanInput::Load { from: [7; 32], amount, into: PurseId::MAIN };
		begun(&wallet, &key(1), Request::Given(load))
	};

	for amount in [LARGEST_LOAD + 1, u64::MAX] {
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
	wallet.coin(2);
	let before = wallet.view();

	let export = pay(4, Destination::Export(PurseId::MAIN));
	let source = ScriptedQuotaSource::new([Ok(quota_now(20))]);
	let refused = with_context(&wallet, source, async |context| {
		let no_phrase = StartContext { entropy: &[3; 15], ..*context };
		start(&no_phrase, &key(1), Retry::Never, export, NOW).await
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
	let earlier_send = spend(wallet.entry(2, 0));
	register_with_status(&wallet.db, 9, earlier_send, "PENDING_SUBMISSION", None);
	let coin = wallet.coin(1);
	let voucher = wallet.entry(3, 0);
	let before = wallet.view();
	let one_token = || ScriptedQuotaSource::new([Ok(quota_now(1)), Ok(quota_now(1))]);

	let payment = pay(10, Destination::Export(PurseId::MAIN));
	let selected = begun_with_quota(&wallet, one_token(), &key(1), payment);
	assert!(matches!(selected, Err(StartError::NoUnloadToken)), "{selected:?}");
	assert_eq!(wallet.view(), before);

	let selection = Selection {
		purse: PurseId::MAIN,
		inputs: vec![coin, voucher],
		splits: Vec::new(),
		outputs: vec![exponent(1), exponent(3)],
	};
	let chosen = PlanInput::Spend { selection, to: Destination::Export(PurseId::MAIN) };
	let given = begun_with_quota(&wallet, one_token(), &key(2), Request::Given(chosen));
	assert!(matches!(given, Err(StartError::NoUnloadToken)), "{given:?}");
	assert_eq!(wallet.view(), before);
}

/// The user became a member of People a minute ago. The kept quota still shows the few
/// tokens of a member of LitePeople, all of them used.
#[test]
fn a_payment_starts_when_a_second_read_shows_enough_tokens() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(3, 0);
	let source = ScriptedQuotaSource::new([Ok(quota_now(0)), Ok(quota_now(20))]);

	let payment = pay(8, Destination::Export(PurseId::MAIN));
	let begun = begun_with_quota(&wallet, source.clone(), &key(1), payment);

	assert!(matches!(begun, Ok(StartOutcome::New(_))), "{begun:?}");
	assert_eq!(source.reads().len(), 2);
}

/// After a restart without a connection nobody knows how many tokens are free. Both apps
/// accept such a payment, and it waits until its unload can be built.
#[test]
fn a_payment_from_vouchers_starts_while_the_tokens_cannot_be_read() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let voucher = wallet.entry(3, 0);
	let source = ScriptedQuotaSource::new([Err(ReadFailed)]);

	let payment = pay(8, Destination::Export(PurseId::MAIN));
	begun_with_quota(&wallet, source, &key(1), payment).unwrap();

	let view = wallet.view();
	let record = view.registrations().records().next().unwrap();
	assert_eq!(record.assets.inputs, [voucher]);
	assert_eq!(record.state.status, DurableTxStatus::PendingSubmission);
}

/// Without a transaction the operation would never get an end.
#[test]
fn a_request_without_anything_to_do_is_refused_and_records_no_operation() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(1);
	let nothing = begun(&wallet, &key(1), pay(0, Destination::Export(PurseId::MAIN)));
	assert!(matches!(nothing, Err(StartError::EmptyRequest)), "{nothing:?}");

	let no_coins = PlanInput::Import { coins: Vec::new(), into: PurseId::MAIN };
	let no_coins = begun(&wallet, &key(1), Request::Given(no_coins));
	assert!(matches!(no_coins, Err(StartError::EmptyRequest)), "{no_coins:?}");
	assert_eq!(wallet.view().operations().count(), 0);
}

/// The policy only says what the user and a product may do. A move between purses is
/// asked for by neither, so it never gives up privacy.
#[test]
fn a_move_between_purses_never_takes_held_back_value() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let to = Destination::Purse(PurseId(4));
	let purse_move = SpendRequest { kind: SpendKind::PurseMove, confirmed: true, ..payment(8, to) };
	let refused = started(&wallet, &key(1), Request::Select(purse_move));
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 0 })), "{refused:?}");
}

/// The user pays another account of the same wallet, for example to try payments out. The
/// coin has a disclosure mark as our own coin, and the import names it as a peer's.
#[test]
fn a_coin_that_this_wallet_handed_out_can_be_claimed_in_the_same_wallet() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let own_coin = wallet.coin(2);
	let export = pay(4, Destination::Export(PurseId::MAIN));
	let exported = started(&wallet, &key(1), export).unwrap().exported;
	block_on(wallet.db.write(move |tx| ledger::commit_marks(tx, &[own_coin]))).unwrap();
	let handed_out = PeerCoin::try_from(exported[0].secret.clone()).unwrap();
	let as_peer_coin = Asset::PeerCoin(exported[0].account);
	observe_coin(&wallet.db, as_peer_coin, present_coin(2, 0, None), NOW);

	let import = PlanInput::Import { coins: vec![handed_out], into: PurseId::MAIN };
	let claimed = started(&wallet, &key(2), Request::Given(import)).unwrap();

	let view = wallet.view();
	assert_eq!(view.disclosure(&own_coin), Some(Disclosure::Committed { claimed_at: None }));
	let claim = view.registrations().record(claimed.records[0]).unwrap();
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
	started(&wallet, &key(1), Request::Given(import)).unwrap();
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
	started(&wallet, &key(1), Request::Given(import)).unwrap();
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
