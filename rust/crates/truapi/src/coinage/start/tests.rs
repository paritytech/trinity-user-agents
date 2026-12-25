use futures::executor::block_on;

use super::*;
use crate::{
	coinage::{
		PolicyValues, PrivacyPolicy, PrivacyPreset, PrivacyThresholds, RecycleAge,
		classification::{Class, CoinClass, classify},
		ledger::{self, AssetKind, CoinRead, EntryOnChain, EntryRead, Mark, ReadOutcome},
		planning::LARGEST_LOAD,
		record_params::{Call, RecordParams},
		registration::{RecordAssets, RegisterError},
		selection::Selection,
		testing::{
			NOW, TestWallet, chain_params, entry_in_ring, observe_allowance, peer_coin,
			register_with_status, unbuilt_engine,
		},
	},
	durable::DurableTxStatus,
};

const ENTROPY: [u8; 16] = [3; 16];

fn key(id: u8) -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [id; 32] }
}

fn started(wallet: &TestWallet, key: &OpKey, request: Request) -> Result<Registered, StartError> {
	let engine = unbuilt_engine(wallet.db.clone());
	let params = chain_params();
	let context = StartContext { engine: &engine, params: &params, entropy: &ENTROPY };
	let step = PlannedStep::new(&wallet.view(), key);
	block_on(start(&context, &step, Retry::Until(NOW + 60), request, NOW))
}

fn pay(amount: u64, to: Destination) -> Request {
	Request::Select(SpendRequest {
		from: PurseId::MAIN,
		amount,
		to,
		initiator: Some(Initiator::User),
		confirmed: false,
	})
}

/// The payment of [`pay`] that a product asks for.
fn product_pay(amount: u64, to: Destination) -> Request {
	let Request::Select(spend) = pay(amount, to) else { unreachable!("a payment is a spend") };
	Request::Select(SpendRequest { initiator: Some(Initiator::Product), ..spend })
}

/// The payment of [`pay`] after the user confirmed that it may take held-back
/// value.
fn confirmed_pay(amount: u64, to: Destination) -> Request {
	let Request::Select(spend) = pay(amount, to) else { unreachable!("a payment is a spend") };
	Request::Select(SpendRequest { confirmed: true, ..spend })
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
	assert!(matches!(
		classify(&coin, &view, NOW, &chain_params()).class,
		Class::Coin(CoinClass::InUse(_))
	));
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
	assert_eq!(
		(view.mark(&four), view.mark(&two)),
		(Some(Mark::Uncommitted), Some(Mark::Uncommitted))
	);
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
	assert!(
		needs_confirmation(&view, &request, NOW, &chain_params()),
		"the only coin is due for recycling"
	);
	let unconfirmed = started(&wallet, &key(1), request);
	assert!(
		matches!(unconfirmed, Err(StartError::InsufficientFunds { available: 0 })),
		"{unconfirmed:?}"
	);
	let confirmed = confirmed_pay(8, Destination::Purse(PurseId(4)));
	assert!(!needs_confirmation(&view, &confirmed, NOW, &chain_params()));
	assert!(
		started(&wallet, &key(1), confirmed).is_ok(),
		"confirmed, it spends the held-back coin"
	);
}

/// A voucher of 8 cents that no readiness rule holds for yet. Its key was seen
/// included a little before [`NOW`], among 8 members, which takes ten minutes.
fn hold_waiting_voucher(wallet: &TestWallet) {
	let entry = EntryOnChain { unloaded: Some(2), ..entry_in_ring(0) };
	let read = ReadOutcome::Entry(EntryRead::Included(entry));
	wallet.hold(PurseId::MAIN, AssetKind::Entry, 3, read);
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

	assert!(!needs_confirmation(&wallet.view(), &product_pay(8, to), NOW, &chain_params()));
	let Request::Select(spend) = product_pay(8, to) else { unreachable!("a payment is a spend") };
	let confirmed = Request::Select(SpendRequest { confirmed: true, ..spend });
	let refused = started(&wallet, &key(1), confirmed);
	assert!(matches!(refused, Err(StartError::InsufficientFunds { available: 0 })), "{refused:?}");
}

/// Both shipped wallets offer held-back value whenever the ready value does not
/// cover the amount. They do not wait for change that is still being minted.
#[test]
fn held_back_value_is_offered_while_change_is_still_being_minted() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	hold_waiting_voucher(&wallet);
	let absent = ReadOutcome::Coin(CoinRead::Absent);
	let change = wallet.hold(PurseId::MAIN, AssetKind::Coin, 5, absent);
	let split = RecordAssets { outputs: vec![change], ..RecordAssets::default() };
	register_with_status(&wallet.db, 9, split, "PENDING", None);

	let request = pay(8, Destination::Purse(PurseId(4)));

	assert!(needs_confirmation(&wallet.view(), &request, NOW, &chain_params()));
}

/// The apps tell the user that the free transfers of the day are used up. With
/// the wrong reason they would say that the money is missing, and a confirmation
/// would lead to a second refusal.
#[test]
fn a_payment_from_waiting_vouchers_without_a_free_token_names_the_token() {
	let wallet = TestWallet::new(PrivacyPreset::Balanced.policy(&PrivacyThresholds::default()));
	block_on(wallet.db.write(|tx| observe_allowance(tx, 0))).unwrap();
	hold_waiting_voucher(&wallet);
	let request = pay(8, Destination::Purse(PurseId(4)));

	assert!(!needs_confirmation(&wallet.view(), &request, NOW, &chain_params()));
	let refused = started(&wallet, &key(1), request);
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
	let engine = unbuilt_engine(wallet.db.clone());
	let params = chain_params();
	let no_phrase = StartContext { engine: &engine, params: &params, entropy: &[3; 15] };

	let export = pay(4, Destination::Export(PurseId::MAIN));
	let step = PlannedStep::new(&wallet.view(), &key(1));
	let refused = block_on(start(&no_phrase, &step, Retry::Never, export, NOW));

	assert!(matches!(refused, Err(StartError::InvalidEntropy(_))), "{refused:?}");
	assert_eq!(wallet.view(), before);
}

/// Each accepted unload uses one of the day's free tokens. Without this check a
/// second payment would hold its coins and vouchers until its deadline, and
/// never be built.
#[test]
fn a_send_with_too_few_tokens_is_refused_and_writes_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	block_on(wallet.db.write(|tx| observe_allowance(tx, 1))).unwrap();
	let earlier = RecordAssets { inputs: vec![wallet.entry(2, 0)], ..RecordAssets::default() };
	register_with_status(&wallet.db, 9, earlier, "PENDING_SUBMISSION", None);
	let coin = wallet.coin(1);
	let voucher = wallet.entry(3, 0);
	let before = wallet.view();

	let selected = begun(&wallet, &key(1), pay(10, Destination::Export(PurseId::MAIN)));
	assert!(matches!(selected, Err(StartError::NoUnloadToken)), "{selected:?}");
	assert_eq!(wallet.view(), before);

	let selection = Selection {
		purse: PurseId::MAIN,
		inputs: vec![coin, voucher],
		splits: Vec::new(),
		outputs: vec![exponent(1), exponent(3)],
	};
	let spend = PlanInput::Spend { selection, to: Destination::Export(PurseId::MAIN) };
	let given = begun(&wallet, &key(2), Request::Given(spend));
	assert!(matches!(given, Err(StartError::NoUnloadToken)), "{given:?}");
	assert_eq!(wallet.view(), before);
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

/// Begins the operation `key` with `request`.
fn begun(wallet: &TestWallet, key: &OpKey, request: Request) -> Result<StartOutcome, StartError> {
	let engine = unbuilt_engine(wallet.db.clone());
	let params = chain_params();
	let context = StartContext { engine: &engine, params: &params, entropy: &ENTROPY };
	let operation = NewOperation { kind: OpKind::Export, arguments: Vec::new() };
	block_on(begin_and_start(&context, key, operation, Retry::Never, request, NOW))
}
