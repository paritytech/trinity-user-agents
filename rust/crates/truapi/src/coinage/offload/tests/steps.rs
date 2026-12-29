//! An offload over several steps, whose transactions a test gives their results.

use super::{progress::run_next_step, *};

/// An offload that has begun, and the wallet it takes its value from.
struct Payment {
	wallet: TestWallet,
	engine: Arc<DurableTxEngine>,
	/// How many tokens are free on chain in every period.
	tokens_on_chain: Arc<TokensOnChain>,
	quota_tracker: UnloadQuotaTracker,
}

/// A chain on which this many tokens are free, whatever the period.
struct TokensOnChain(Mutex<u32>);

#[async_trait::async_trait]
impl UnloadQuotaSource for TokensOnChain {
	async fn read_quota(
		&self,
		period: u32,
		_: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		let tokens = MemberTokens::new(PERSON_RING, *self.0.lock(), BTreeSet::new());
		Ok(UnloadQuota::of_member(period, tokens))
	}
}

impl Payment {
	/// Begins the offload of `amount` from `wallet` and runs its first step.
	fn begin(wallet: TestWallet, amount: u64) -> Self {
		let payment = Self::begin_only(wallet, amount);
		payment.resume();
		payment
	}

	/// Begins the offload of `amount` from `wallet`. 20 tokens are free.
	fn begin_only(wallet: TestWallet, amount: u64) -> Self {
		let engine = unbuilt_engine(wallet.db.clone());
		let tokens_on_chain = Arc::new(TokensOnChain(Mutex::new(20)));
		let quota_tracker = UnloadQuotaTracker::new(tokens_on_chain.clone());
		quota_tracker.record_build(quota_at(NOW, 20), &[]);
		let payment = Self { wallet, engine, tokens_on_chain, quota_tracker };
		let params = chain_params();
		let context = payment.context(&params);
		let begun = block_on(begin(&context, &key(), offload(amount), NOW)).unwrap();
		assert_eq!(begun, Begun::New);
		payment
	}

	fn context<'a>(&'a self, params: &'a ChainParams) -> StartContext<'a> {
		let Self { engine, quota_tracker, .. } = self;
		StartContext { store: &self.wallet.db, engine, quota_tracker, params, entropy: &ENTROPY }
	}

	/// Runs the next step of every open offload, as each block does.
	fn resume(&self) {
		self.resume_at(NOW);
	}

	fn resume_at(&self, now: u64) {
		let (params, view) = (chain_params(), self.wallet.view());
		let context = self.context(&params);
		let runner = StepRunner { context: &context, view: &view, now };
		block_on(resume_due(&runner)).unwrap();
	}

	/// Plans the next step of the offload on `view` and carries it out. Returns the step.
	fn run_on(&self, view: &Snapshot) -> OffloadStep {
		let params = chain_params();
		let context = self.context(&params);
		let operation = view.operation(&key()).unwrap();
		block_on(run_next_step(&StepRunner { context: &context, view, now: NOW }, operation))
			.unwrap();
		let quota = self.quota_tracker.known_quota(NOW, &params);
		let facts = WalletFacts { view, quota: quota.as_ref(), now: NOW, params: &params };
		let offload = operation.arguments_as().unwrap();
		OffloadPlanner { facts, key: &key(), offload: &offload }.next_step()
	}

	fn step_wait(&self) -> Option<StepWait> {
		self.wallet.view().operation(&key()).unwrap().step_wait
	}

	/// Sets how many tokens are free, which the wallet knows at once.
	fn set_tokens(&self, tokens: u32) {
		*self.tokens_on_chain.0.lock() = tokens;
		self.quota_tracker.record_build(quota_at(NOW, tokens), &[]);
	}

	fn calls(&self) -> Vec<Call> {
		self.records().into_iter().map(|facts| facts.params().unwrap().call()).collect()
	}

	fn records(&self) -> Vec<RecordFacts> {
		self.wallet.view().registrations().operation_records(&key()).cloned().collect()
	}

	/// Gives the transaction at `index` a status.
	fn set_status(&self, index: usize, status: &'static str, failure: Option<&'static str>) {
		set_status(&self.wallet.db, self.records()[index].record, status, failure);
	}

	/// Shows the entry that the transaction at `index` creates in ring 5.
	fn show_output(&self, index: usize) {
		self.show(self.records()[index].assets.outputs[0], entry_in_ring(5));
	}

	/// Shows `entry` as `on_chain` in the best block.
	fn show(&self, entry: Asset, on_chain: EntryOnChain) {
		observe_entry(&self.wallet.db, entry, EntryRead::Included(on_chain), NOW);
	}

	fn request_cancel(&self) {
		let cancel = |tx: &rusqlite::Transaction<'_>| operation::request_cancel(tx, &key());
		block_on(self.wallet.db.write_interactive(cancel)).unwrap();
	}

	fn end(&self) -> Option<OperationEnd> {
		self.wallet.view().operation(&key()).unwrap().end
	}
}

const PAY_OUT: Call = Call::UnloadToExternal(PAYEE);

#[test]
fn each_step_waits_one_token_period_at_most() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);

	let payment = Payment::begin(wallet, 10);

	let params = payment.records()[0].params();
	assert_eq!(params, Some(RecordParams::unbuilt(PAY_OUT, Retry::Until(NOW + 86_400))));
}

/// The amount that is left is known only once the first unload is final. The other
/// entry would cover it, so a plan before that would pay twice.
#[test]
fn an_external_payment_plans_no_second_unload_before_the_first_is_final() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	wallet.add_entry(4, 1);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.calls(), [PAY_OUT]);

	for status in ["PENDING", "PENDING_SUCCESS"] {
		payment.set_status(0, status, None);
		payment.resume();
		assert_eq!(payment.calls(), [PAY_OUT], "{status}");
	}

	payment.set_status(0, "FINALIZED_SUCCESS", None);
	payment.resume();
	assert_eq!(payment.calls(), [PAY_OUT]);
	assert_eq!(payment.end(), Some(OperationEnd::Done));
}

/// The caller runs the first step itself, and the next block runs every open payment. An
/// entry that a block shows in between makes the second run choose another one, which no
/// other transaction holds. Paying both would send the amount twice.
#[test]
fn a_payment_is_sent_once_when_two_runs_plan_it_on_different_entries() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let small = wallet.add_entry(3, 0);
	let payment = Payment::begin_only(wallet, 8);
	let before = payment.wallet.view();
	let large = payment.wallet.add_entry(4, 1);
	payment.resume();
	assert_eq!(payment.records()[0].assets.inputs, [large]);

	let step = payment.run_on(&before);

	let OffloadStep::PayOut(selection) = step else { panic!("the old state has {small:?}") };
	assert_eq!(selection.inputs(), [small]);
	assert_eq!(payment.calls(), [PAY_OUT]);
}

/// Nothing covered the payment yet when the older run read the wallet. The end that it
/// stores would leave the unload of the newer run without a payment.
#[test]
fn an_older_run_neither_ends_a_payment_nor_makes_it_wait() {
	let payment = Payment::begin_only(TestWallet::new(PrivacyPolicy::fastest()), 8);
	let without_money = payment.wallet.view();
	let entry = allocate_asset(&payment.wallet.db, AssetKind::Entry, 3);
	let with_arriving_money = payment.wallet.view();
	payment.show(entry, entry_in_ring(0));
	payment.resume();
	assert_eq!(payment.calls(), [PAY_OUT]);

	assert_eq!(payment.run_on(&without_money), OffloadStep::Failed);
	assert_eq!(payment.run_on(&with_arriving_money), OffloadStep::Wait(StepWait::NextRun));

	assert_eq!(payment.end(), None);
	assert_eq!(payment.step_wait(), None);
}

/// The ring had ten members when the wait was computed, which gave ten minutes. It fills up
/// long before that, and the balance shows the entry as ready. The payment is not planned
/// before the stored time, so that not every block does the work.
#[test]
fn a_waiting_payment_is_planned_at_its_stored_time_and_not_before() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	let entry = entry_seen_at(&wallet, 4, 0, NOW - 100);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.step_wait(), Some(StepWait::Until(NOW + 500)));
	let filled = EntryOnChain { members: 200, included: 200, ..entry_in_ring(0) };
	payment.show(entry, EntryOnChain { unloaded: Some(0), ..filled });

	payment.resume_at(NOW + 499);
	assert_eq!(payment.calls(), [] as [Call; 0]);

	payment.resume_at(NOW + 500);
	assert_eq!(payment.calls(), [PAY_OUT]);
	assert_eq!(payment.step_wait(), None);
}

/// A recycling reserves no token for the unload that follows it. The payment goes on the
/// next day, because its coins are recycled already. A token that is free again a minute
/// later does not make it go on earlier.
#[test]
fn an_external_payment_waits_for_the_tokens_of_the_next_day() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let payment = Payment::begin(wallet, 10);
	payment.set_status(0, "FINALIZED_SUCCESS", None);
	payment.show_output(0);
	payment.set_tokens(0);
	payment.resume();
	let next_period = next_period_start(NOW, &chain_params());
	assert_eq!(next_period, 1_036_800);
	assert_eq!(payment.step_wait(), Some(StepWait::Until(next_period)));

	payment.set_tokens(1);
	payment.resume();
	assert_eq!(payment.calls(), [Call::Recycle]);

	payment.resume_at(next_period);
	assert_eq!(payment.calls(), [Call::Recycle, PAY_OUT]);
}

/// The wait for the next day is long, and the number in memory can be hours old. The user may
/// have become a member of People since then.
#[test]
fn a_payment_reads_the_tokens_again_before_it_waits_for_the_next_day() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let payment = Payment::begin_only(wallet, 10);
	payment.set_tokens(0);
	*payment.tokens_on_chain.0.lock() = 5;

	payment.resume();

	assert_eq!(payment.calls(), [PAY_OUT]);
}

/// Nobody has to wait for a payment that they do not want any more.
#[test]
fn a_cancelled_payment_ends_before_its_stored_time() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	entry_seen_at(&wallet, 4, 0, NOW - 100);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.step_wait(), Some(StepWait::Until(NOW + 500)));

	payment.request_cancel();
	payment.resume();

	assert_eq!(payment.end(), Some(OperationEnd::Cancelled));
}

/// It is planned again every two seconds. A write each time would wake everyone who observes
/// the operations.
#[test]
fn a_payment_that_waits_for_the_next_block_stores_that_once() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	allocate_asset(&wallet.db, AssetKind::Entry, 4);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.step_wait(), Some(StepWait::NextRun));
	let count_changes = || {
		let changes = payment.wallet.db.write(|tx| Ok(tx.total_changes()));
		block_on(changes).unwrap()
	};
	let changes_before = count_changes();

	payment.resume();

	assert_eq!(count_changes(), changes_before);
}

#[test]
fn an_external_payment_goes_on_after_recycling_in_a_best_block() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let payment = Payment::begin(wallet, 10);
	payment.resume();
	assert_eq!(payment.calls(), [Call::Recycle], "no block shows the entry yet");

	payment.set_status(0, "PENDING_SUCCESS", None);
	payment.show_output(0);
	payment.resume();

	assert_eq!(payment.calls(), [Call::Recycle, PAY_OUT]);
}

/// The policy of each unload has already retried it until its deadline. Another plan
/// for the rest could go on without end.
#[test]
fn a_payment_with_a_failed_unload_ends_as_partly_paid() {
	for failure in ["DISPATCH_FAILED", "EXPIRED", "ABANDONED"] {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		wallet.add_entry(3, 0);
		wallet.add_entry(3, 1);
		let payment = Payment::begin(wallet, 16);
		assert_eq!(payment.calls(), [PAY_OUT, PAY_OUT], "one unload per ring");
		payment.set_status(0, "FINALIZED_SUCCESS", None);
		payment.set_status(1, "FAILURE", Some(failure));

		payment.resume();

		assert_eq!(payment.calls().len(), 2, "{failure}");
		assert_eq!(payment.end(), Some(OperationEnd::Failed), "{failure}");
		assert_eq!(paid_out_value(&payment.wallet.view(), &key()), 8, "{failure}");
		payment.resume();
		assert_eq!(payment.calls().len(), 2, "nothing runs after the end");
	}
}

/// The sweep or another payment can take a coin first. The money then comes back as
/// an entry or not at all, and less than the amount never leaves.
#[test]
fn entries_that_another_operation_took_are_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(3, 0);
	let taken = wallet.add_entry(2, 1);
	let record = register_with_status(&wallet.db, 2, spend(taken), "PENDING", None);
	assert_eq!(step_of(&wallet, 12), OffloadStep::Wait(StepWait::NextRun));

	set_status(&wallet.db, record, "FINALIZED_SUCCESS", None);

	assert_eq!(step_of(&wallet, 12), OffloadStep::Failed);
}

/// The submission policy ends what is not sent yet. What was sent can still land, so the end comes
/// after its result.
#[test]
fn a_cancelled_payment_ends_once_nothing_of_it_is_open() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let payment = Payment::begin(wallet, 10);
	payment.set_status(0, "PENDING", None);
	payment.request_cancel();
	payment.resume();
	assert_eq!(payment.end(), None);

	payment.set_status(0, "FAILURE", Some("ABANDONED"));
	payment.resume();

	assert_eq!(payment.end(), Some(OperationEnd::Cancelled));
}

#[test]
fn the_value_paid_out_is_the_inputs_less_their_reloaded_change() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(3, 0);
	wallet.add_entry(2, 1);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.records().len(), 2);
	for index in 0..2 {
		payment.set_status(index, "FINALIZED_SUCCESS", None);
	}
	assert_eq!(paid_out_value(&payment.wallet.view(), &key()), 10, "8 and 4 less 2 of change");
}

/// The read of the tokens takes seconds. Meanwhile the unload of another payment is built. In
/// the old ledger it still needs a token, and the new number counts its token as used. Counted
/// twice, it would leave this payment without a token until the next day.
#[test]
fn a_payment_counts_the_tokens_on_the_ledger_from_after_the_second_read() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let other_entry = wallet.add_entry(4, 1);
	let payment = Payment::begin_only(wallet, 10);
	let params = RecordParams::unbuilt(Call::UnloadToCoins, Retry::Until(NOW + 600)).to_params();
	let assets = RecordAssets { inputs: vec![other_entry], outputs: Vec::new() };
	let other = OpKey { scope: b"p".to_vec(), id: [2; 32] };
	let records = vec![(assets, params)];
	let unload =
		register_records(&payment.engine, &other, Admission::Ordinary, records).unwrap()[0];
	payment.set_tokens(1);
	let before = payment.wallet.view();
	set_status(&payment.wallet.db, unload, "FAILURE", Some("EXPIRED"));

	payment.run_on(&before);

	assert_eq!(payment.calls(), [PAY_OUT]);
}

/// Nobody can say what a transaction has paid out whose stored parameters do not decode. A plan
/// for the whole amount would pay it a second time.
#[test]
fn a_payment_with_an_unreadable_transaction_pays_nothing_more() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let other_entry = wallet.add_entry(4, 1);
	let payment = Payment::begin_only(wallet, 10);
	let assets = RecordAssets { inputs: vec![other_entry], outputs: Vec::new() };
	let records = vec![(assets, PolicyParams(vec![0xff]))];
	register_records(&payment.engine, &key(), Admission::Ordinary, records).unwrap();
	payment.set_status(0, "FINALIZED_SUCCESS", None);

	payment.resume();

	assert_eq!(payment.records().len(), 1);
	assert_eq!(payment.end(), Some(OperationEnd::Failed));
}
