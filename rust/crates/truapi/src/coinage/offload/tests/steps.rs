//! An offload over several steps, whose transactions a test gives their results.

use super::{progress::run_next_step, *};

/// An offload that has begun, and the wallet it takes its value from.
struct TestOffload {
	wallet: TestWallet,
	engine: Arc<DurableTxEngine>,
	/// How many tokens are free on chain in every period.
	tokens_on_chain: Arc<TokensOnChain>,
	quota_tracker: UnloadQuotaTracker,
}

/// A chain on which this many tokens are free, whatever the period, or one that cannot be read.
struct TokensOnChain(Mutex<Result<u32, ReadFailed>>);

#[async_trait::async_trait]
impl UnloadQuotaSource for TokensOnChain {
	async fn read_quota(
		&self,
		period: u32,
		_: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		let tokens = MemberTokens::new(PERSON_RING, (*self.0.lock())?, BTreeSet::new());
		Ok(UnloadQuota::of_member(period, tokens))
	}
}

impl TestOffload {
	/// Begins the offload of `amount` from `wallet` and runs its first step.
	fn begin(wallet: TestWallet, amount: u64) -> Self {
		let offload = Self::begin_only(wallet, amount);
		offload.resume();
		offload
	}

	/// Begins the offload of `amount` from `wallet`. 20 tokens are free.
	fn begin_only(wallet: TestWallet, amount: u64) -> Self {
		let engine = unbuilt_engine(wallet.db.clone());
		let tokens_on_chain = Arc::new(TokensOnChain(Mutex::new(Ok(20))));
		let quota_tracker = UnloadQuotaTracker::new(tokens_on_chain.clone());
		quota_tracker.record_build(quota_at(NOW, 20), &[]);
		let begun_offload = Self { wallet, engine, tokens_on_chain, quota_tracker };
		let params = chain_params();
		let context = begun_offload.context(&params);
		let begun = block_on(begin(&context, &key(), offload(amount), NOW)).unwrap();
		assert_eq!(begun, Begun::New);
		begun_offload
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

	/// Runs the next step of the offload as a run that has read the ledger as `view`.
	fn run_on(&self, view: &Snapshot) {
		let params = chain_params();
		let context = self.context(&params);
		let operation = view.operation(&key()).unwrap();
		block_on(run_next_step(&StepRunner { context: &context, view, now: NOW }, operation))
			.unwrap();
	}

	/// The step that such a run plans.
	fn step_planned_on(&self, view: &Snapshot) -> OffloadStep {
		let params = chain_params();
		let quota = self.quota_tracker.known_quota(NOW, &params);
		let facts = WalletFacts { view, quota: quota.as_ref(), now: NOW, params: &params };
		let offload = view.operation(&key()).unwrap().arguments_as().unwrap();
		OffloadPlanner { facts, key: &key(), offload: &offload }.next_step()
	}

	fn step_wait(&self) -> Option<StepWait> {
		self.wallet.view().operation(&key()).unwrap().step_wait
	}

	/// Sets how many tokens are free, which the wallet knows at once.
	fn set_tokens(&self, tokens: u32) {
		*self.tokens_on_chain.0.lock() = Ok(tokens);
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

	let offload = TestOffload::begin(wallet, 10);

	let params = offload.records()[0].params();
	assert_eq!(params, Some(RecordParams::unbuilt(PAY_OUT, Retry::Until(NOW + 86_400))));
}

/// The amount that is left is known only once the first unload is final. The other
/// entry would cover it, so a plan before that would pay twice.
#[test]
fn an_offload_plans_no_second_unload_before_the_first_is_final() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	wallet.add_entry(4, 1);
	let offload = TestOffload::begin(wallet, 10);
	assert_eq!(offload.calls(), [PAY_OUT]);

	for status in ["PENDING", "PENDING_SUCCESS"] {
		offload.set_status(0, status, None);
		offload.resume();
		assert_eq!(offload.calls(), [PAY_OUT], "{status}");
	}

	offload.set_status(0, "FINALIZED_SUCCESS", None);
	offload.resume();
	assert_eq!(offload.calls(), [PAY_OUT]);
	assert_eq!(offload.end(), Some(OperationEnd::Done));
}

/// The caller runs the first step itself, and the next block runs every open offload. An
/// entry that a block shows in between makes the second run choose another one, which no
/// other transaction holds. Paying both would send the amount twice.
#[test]
fn an_offload_is_sent_once_when_two_runs_plan_it_on_different_entries() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let small = wallet.add_entry(3, 0);
	let offload = TestOffload::begin_only(wallet, 8);
	let before = offload.wallet.view();
	let large = offload.wallet.add_entry(4, 1);
	offload.resume();
	assert_eq!(offload.records()[0].assets.inputs, [large]);

	let OffloadStep::PayOut(selection) = offload.step_planned_on(&before) else {
		panic!("the old state has {small:?}")
	};
	assert_eq!(selection.inputs(), [small]);
	offload.run_on(&before);

	assert_eq!(offload.calls(), [PAY_OUT]);
}

/// Nothing covered the offload yet when the older run read the wallet. The end that it
/// stores would leave the unload of the newer run without a payment.
#[test]
fn an_older_run_neither_ends_an_offload_nor_makes_it_wait() {
	let offload = TestOffload::begin_only(TestWallet::new(PrivacyPolicy::fastest()), 8);
	let without_money = offload.wallet.view();
	let entry = allocate_asset(&offload.wallet.db, AssetKind::Entry, 3);
	let with_arriving_money = offload.wallet.view();
	offload.show(entry, entry_in_ring(0));
	offload.resume();
	assert_eq!(offload.calls(), [PAY_OUT]);

	assert_eq!(offload.step_planned_on(&without_money), OffloadStep::Failed);
	offload.run_on(&without_money);
	let wait = OffloadStep::Wait(StepWait::NextRun);
	assert_eq!(offload.step_planned_on(&with_arriving_money), wait);
	offload.run_on(&with_arriving_money);

	assert_eq!(offload.end(), None);
	assert_eq!(offload.step_wait(), None);
}

/// The ring had ten members when the wait was computed, which gave ten minutes. It fills up
/// long before that, and the balance shows the entry as ready. The offload is not planned
/// before the stored time, so that not every block does the work.
#[test]
fn a_waiting_offload_is_planned_at_its_stored_time_and_not_before() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	let entry = entry_seen_at(&wallet, 4, 0, NOW - 100);
	let offload = TestOffload::begin(wallet, 10);
	assert_eq!(offload.step_wait(), Some(StepWait::Until(NOW + 500)));
	let filled = EntryOnChain { members: 200, included: 200, ..entry_in_ring(0) };
	offload.show(entry, EntryOnChain { unloaded: Some(0), ..filled });

	offload.resume_at(NOW + 499);
	assert_eq!(offload.calls(), [] as [Call; 0]);

	offload.resume_at(NOW + 500);
	assert_eq!(offload.calls(), [PAY_OUT]);
	assert_eq!(offload.step_wait(), None);
}

/// A recycling reserves no token for the unload that follows it. The offload goes on the
/// next day, because its coins are recycled already. A token that is free again a minute
/// later does not make it go on earlier.
#[test]
fn an_offload_waits_for_the_tokens_of_the_next_day() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let offload = TestOffload::begin(wallet, 10);
	offload.set_status(0, "FINALIZED_SUCCESS", None);
	offload.show_output(0);
	offload.set_tokens(0);
	offload.resume();
	let next_period = next_period_start(NOW, &chain_params());
	assert_eq!(next_period, 1_036_800);
	assert_eq!(offload.step_wait(), Some(StepWait::Until(next_period)));

	offload.set_tokens(1);
	offload.resume();
	assert_eq!(offload.calls(), [Call::Recycle]);

	offload.resume_at(next_period);
	assert_eq!(offload.calls(), [Call::Recycle, PAY_OUT]);
}

/// The wait for the next day is long, and the number in memory can be hours old. The user may
/// have become a member of People since then.
#[test]
fn an_offload_reads_the_tokens_again_before_it_waits_for_the_next_day() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let offload = TestOffload::begin_only(wallet, 10);
	offload.set_tokens(0);
	*offload.tokens_on_chain.0.lock() = Ok(5);

	offload.resume();

	assert_eq!(offload.calls(), [PAY_OUT]);
}

/// Nobody has to wait for an offload that they do not want any more.
#[test]
fn a_cancelled_offload_ends_before_its_stored_time() {
	let wallet = TestWallet::new(waiting_policy(HeldBackSpend::Never));
	entry_seen_at(&wallet, 4, 0, NOW - 100);
	let offload = TestOffload::begin(wallet, 10);
	assert_eq!(offload.step_wait(), Some(StepWait::Until(NOW + 500)));

	offload.request_cancel();
	offload.resume();

	assert_eq!(offload.end(), Some(OperationEnd::Cancelled));
}

/// The user cancels after a run has planned the payout. The money must stay in the purse.
#[test]
fn an_offload_that_is_cancelled_after_its_step_was_planned_pays_nothing() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let offload = TestOffload::begin_only(wallet, 10);
	let before = offload.wallet.view();
	offload.request_cancel();

	assert!(matches!(offload.step_planned_on(&before), OffloadStep::PayOut(_)));
	offload.run_on(&before);

	assert_eq!(offload.calls(), [] as [Call; 0]);
}

/// The second read of the tokens takes seconds, and the user can cancel meanwhile. The offload
/// ends then, and does not wait for the next block to notice.
#[test]
fn an_offload_that_is_cancelled_during_the_second_read_ends_at_once() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let offload = TestOffload::begin_only(wallet, 10);
	offload.set_tokens(0);
	let before = offload.wallet.view();
	offload.request_cancel();

	offload.run_on(&before);

	assert_eq!(offload.end(), Some(OperationEnd::Cancelled));
}

/// The known number shows no free token, and the chain cannot be asked. Trying again at each
/// block would read the chain every two seconds, so the offload waits for the new tokens.
#[test]
fn an_offload_waits_for_the_next_day_when_the_second_read_fails() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let offload = TestOffload::begin_only(wallet, 10);
	offload.set_tokens(0);
	*offload.tokens_on_chain.0.lock() = Err(ReadFailed);

	offload.resume();

	let next_period = next_period_start(NOW, &chain_params());
	assert_eq!(offload.step_wait(), Some(StepWait::Until(next_period)));
	assert_eq!(offload.calls(), [] as [Call; 0]);
}

/// It is planned again every two seconds. A write each time would wake everyone who observes
/// the operations.
#[test]
fn an_offload_that_waits_for_the_next_block_stores_that_once() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	allocate_asset(&wallet.db, AssetKind::Entry, 4);
	let offload = TestOffload::begin(wallet, 10);
	assert_eq!(offload.step_wait(), Some(StepWait::NextRun));
	let count_changes = || {
		let changes = offload.wallet.db.write(|tx| Ok(tx.total_changes()));
		block_on(changes).unwrap()
	};
	let changes_before = count_changes();

	offload.resume();

	assert_eq!(count_changes(), changes_before);
}

#[test]
fn an_offload_goes_on_after_recycling_in_a_best_block() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let offload = TestOffload::begin(wallet, 10);
	offload.resume();
	assert_eq!(offload.calls(), [Call::Recycle], "no block shows the entry yet");

	offload.set_status(0, "PENDING_SUCCESS", None);
	offload.show_output(0);
	offload.resume();

	assert_eq!(offload.calls(), [Call::Recycle, PAY_OUT]);
}

/// The policy of each unload has already retried it until its deadline. Another plan
/// for the rest could go on without end.
#[test]
fn an_offload_with_a_failed_unload_ends_as_partly_paid() {
	for failure in ["DISPATCH_FAILED", "EXPIRED", "ABANDONED"] {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		wallet.add_entry(3, 0);
		wallet.add_entry(3, 1);
		let offload = TestOffload::begin(wallet, 16);
		assert_eq!(offload.calls(), [PAY_OUT, PAY_OUT], "one unload per ring");
		offload.set_status(0, "FINALIZED_SUCCESS", None);
		offload.set_status(1, "FAILURE", Some(failure));

		offload.resume();

		assert_eq!(offload.calls().len(), 2, "{failure}");
		assert_eq!(offload.end(), Some(OperationEnd::Failed), "{failure}");
		assert_eq!(paid_out_value(&offload.wallet.view(), &key()), Some(8), "{failure}");
		offload.resume();
		assert_eq!(offload.calls().len(), 2, "nothing runs after the end");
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
fn a_cancelled_offload_ends_once_nothing_of_it_is_open() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_coin(4);
	let offload = TestOffload::begin(wallet, 10);
	offload.set_status(0, "PENDING", None);
	offload.request_cancel();
	offload.resume();
	assert_eq!(offload.end(), None);

	offload.set_status(0, "FAILURE", Some("ABANDONED"));
	offload.resume();

	assert_eq!(offload.end(), Some(OperationEnd::Cancelled));
}

#[test]
fn the_value_paid_out_is_the_inputs_less_their_reloaded_change() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(3, 0);
	wallet.add_entry(2, 1);
	let offload = TestOffload::begin(wallet, 10);
	assert_eq!(offload.records().len(), 2);
	for index in 0..2 {
		offload.set_status(index, "FINALIZED_SUCCESS", None);
	}
	assert_eq!(
		paid_out_value(&offload.wallet.view(), &key()),
		Some(10),
		"8 and 4 less 2 of change"
	);
}

/// The read of the tokens takes seconds. Meanwhile the unload of another payment is built. In
/// the old ledger it still needs a token, and the new number counts its token as used. Counted
/// twice, it would leave this offload without a token until the next day.
#[test]
fn an_offload_counts_the_tokens_on_the_ledger_from_after_the_second_read() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let other_entry = wallet.add_entry(4, 1);
	let offload = TestOffload::begin_only(wallet, 10);
	let params = RecordParams::unbuilt(Call::UnloadToCoins, Retry::Until(NOW + 600)).to_params();
	let assets = RecordAssets { inputs: vec![other_entry], outputs: Vec::new() };
	let other = OpKey { scope: b"p".to_vec(), id: [2; 32] };
	let records = vec![(assets, params)];
	let unload =
		register_records(&offload.engine, &other, Admission::Ordinary, records).unwrap()[0];
	offload.set_tokens(1);
	let before = offload.wallet.view();
	set_status(&offload.wallet.db, unload, "FAILURE", Some("EXPIRED"));

	offload.run_on(&before);

	assert_eq!(offload.calls(), [PAY_OUT]);
}

/// Nobody can say what a transaction has paid out whose stored parameters do not decode. A plan
/// for the whole amount would pay it a second time.
#[test]
fn an_offload_with_an_unreadable_transaction_pays_nothing_more() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.add_entry(4, 0);
	let other_entry = wallet.add_entry(4, 1);
	let offload = TestOffload::begin_only(wallet, 10);
	let assets = RecordAssets { inputs: vec![other_entry], outputs: Vec::new() };
	let records = vec![(assets, PolicyParams(vec![0xff]))];
	register_records(&offload.engine, &key(), Admission::Ordinary, records).unwrap();
	offload.set_status(0, "FINALIZED_SUCCESS", None);

	offload.resume();

	assert_eq!(offload.records().len(), 1);
	assert_eq!(offload.end(), Some(OperationEnd::Failed));
}
