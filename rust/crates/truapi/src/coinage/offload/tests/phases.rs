//! An offload over several phases, whose transactions a test gives their results.

use super::{
	progress::{advance, run_next_phase},
	*,
};

/// An offload that has begun, and the wallet it takes its value from.
struct Payment {
	wallet: TestWallet,
	engine: Arc<DurableTxEngine>,
}

impl Payment {
	/// Begins the offload of `amount` from `wallet` and runs its first plan.
	fn begin(wallet: TestWallet, amount: u64) -> Self {
		let payment = Self::begin_only(wallet, amount);
		payment.resume();
		payment
	}

	/// Begins the offload of `amount` from `wallet`.
	fn begin_only(wallet: TestWallet, amount: u64) -> Self {
		let begun =
			block_on(begin(&wallet.db, &key(), offload(amount), NOW, &chain_params())).unwrap();
		assert_eq!(begun, Begun::New);
		let engine = unbuilt_engine(wallet.db.clone());
		Self { wallet, engine }
	}

	/// Runs F2's step for offloads once. Returns the offloads it advanced.
	fn resume(&self) -> Vec<OpKey> {
		let params = chain_params();
		let context = StartContext { engine: &self.engine, params: &params, entropy: &ENTROPY };
		block_on(resume_due(&context, &self.wallet.db, NOW)).unwrap()
	}

	/// Plans the next phase of the offload of `amount` on `view` and carries it out.
	fn run_on(&self, view: &Snapshot, amount: u64) -> Phase {
		let params = chain_params();
		let context = StartContext { engine: &self.engine, params: &params, entropy: &ENTROPY };
		let (store, key, offload) = (&self.wallet.db, key(), offload(amount));
		block_on(run_next_phase(&context, store, view, &key, &offload, NOW)).unwrap()
	}

	fn step_wait(&self) -> Option<StepWait> {
		self.wallet.view().operation(&key()).unwrap().step_wait
	}

	fn set_tokens(&self, tokens: u32) {
		block_on(self.wallet.db.write(move |tx| observe_allowance(tx, tokens))).unwrap();
	}

	fn calls(&self) -> Vec<Call> {
		self.records().into_iter().map(|facts| facts.params().unwrap().call).collect()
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
		let read = ReadOutcome::Entry(EntryRead::Included(on_chain));
		let reads = reads_at_block_one(vec![(Subject::Asset(entry), read)]);
		let observe =
			move |tx: &rusqlite::Transaction<'_>| record_observations(tx, &reads, NOW, 255);
		block_on(self.wallet.db.write(observe)).unwrap();
	}

	fn end(&self) -> Option<OperationEnd> {
		self.wallet.view().operation(&key()).unwrap().end
	}
}

const PAY_OUT: Call = Call::UnloadToExternal([7; 32]);

#[test]
fn each_phase_waits_one_token_period_at_most() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(4, 0);

	let payment = Payment::begin(wallet, 10);

	let params = payment.records()[0].params();
	assert_eq!(params, Some(RecordParams::unbuilt(PAY_OUT, Retry::Until(NOW + 86_400))));
}

/// The amount that is left is known only once the first unload is final. The other
/// entry would cover it, so a plan before that would pay twice.
#[test]
fn an_external_payment_plans_no_second_unload_before_the_first_is_final() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(4, 0);
	wallet.entry(4, 1);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.calls(), [PAY_OUT]);

	for status in ["PENDING", "PENDING_SUCCESS"] {
		payment.set_status(0, status, None);
		assert!(payment.resume().is_empty(), "{status}");
		assert_eq!(payment.calls(), [PAY_OUT], "{status}");
	}

	payment.set_status(0, "FINALIZED_SUCCESS", None);
	assert_eq!(payment.resume(), [key()]);
	assert_eq!(payment.calls(), [PAY_OUT]);
	assert_eq!(payment.end(), Some(OperationEnd::Done));
}

/// The caller runs the first phase itself, and the next block runs every open payment. A
/// voucher that a block shows in between makes the second run choose another one, which no
/// other transaction holds. Paying both would send the amount twice.
#[test]
fn a_payment_is_sent_once_when_two_runs_plan_it_on_different_vouchers() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let small = wallet.entry(3, 0);
	let payment = Payment::begin_only(wallet, 8);
	let before = payment.wallet.view();
	let large = payment.wallet.entry(4, 1);
	payment.resume();
	assert_eq!(payment.records()[0].assets.inputs, [large]);

	let phase = payment.run_on(&before, 8);

	let Phase::Offboard(selection) = phase else { panic!("the old state has {small:?}") };
	assert_eq!(selection.inputs, [small]);
	assert_eq!(payment.calls(), [PAY_OUT]);
}

/// Nothing covered the payment yet when the older run read the wallet. The end that it
/// stores would leave the unload of the newer run without a payment.
#[test]
fn an_older_run_neither_ends_a_payment_nor_makes_it_wait() {
	let payment = Payment::begin_only(TestWallet::new(PrivacyPolicy::fastest()), 8);
	let without_money = payment.wallet.view();
	let entry = payment.wallet.hold(PurseId::MAIN, AssetKind::Entry, 3, ReadOutcome::Failed);
	let with_arriving_money = payment.wallet.view();
	payment.show(entry, entry_in_ring(0));
	payment.resume();
	assert_eq!(payment.calls(), [PAY_OUT]);

	assert_eq!(payment.run_on(&without_money, 8), Phase::Failed);
	assert_eq!(payment.run_on(&with_arriving_money, 8), Phase::Wait(StepWait::NextRun));

	assert_eq!(payment.end(), None);
	assert_eq!(payment.step_wait(), None);
}

/// The ring had ten members when the wait was computed, which gave ten minutes. It fills
/// up long before that, and the balance shows the voucher as ready.
#[test]
fn a_waiting_payment_goes_on_as_soon_as_its_ring_has_filled() {
	let wallet = TestWallet::new(dwell_policy(HeldBackSpend::Never));
	let entry = entry_seen_at(&wallet, 4, 0, NOW - 100);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.step_wait(), Some(StepWait::Until(NOW + 500)));

	let filled = EntryOnChain { members: 200, included: 200, ..entry_in_ring(0) };
	payment.show(entry, EntryOnChain { unloaded: Some(0), ..filled });
	payment.resume();

	assert_eq!(payment.calls(), [PAY_OUT]);
	assert_eq!(payment.step_wait(), None);
}

/// An unload that waits keeps the last token of the day. When it is cancelled a minute
/// later, the token is free again.
#[test]
fn a_payment_that_waits_for_a_token_goes_on_as_soon_as_one_is_free() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(4);
	let payment = Payment::begin(wallet, 10);
	payment.set_status(0, "FINALIZED_SUCCESS", None);
	payment.show_output(0);
	payment.set_tokens(0);
	payment.resume();
	let next_period = next_period_start(NOW, &chain_params());
	assert_eq!(payment.step_wait(), Some(StepWait::Until(next_period)));

	payment.set_tokens(1);
	payment.resume();

	assert_eq!(payment.calls(), [Call::Recycle, PAY_OUT]);
}

/// The layer tells the caller how the payment ended. A failed one must not read as paid.
#[test]
fn a_payment_that_has_failed_answers_that_it_failed() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.end(), Some(OperationEnd::Failed));

	let params = chain_params();
	let context = StartContext { engine: &payment.engine, params: &params, entropy: &ENTROPY };
	let phase = block_on(advance(&context, &payment.wallet.db, &key(), &offload(10), NOW)).unwrap();

	assert_eq!(phase, Phase::Failed);
}

#[test]
fn an_external_payment_goes_on_after_recycling_in_a_best_block() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(4);
	let payment = Payment::begin(wallet, 10);
	assert!(payment.resume().is_empty(), "no block shows the entry yet");
	assert_eq!(payment.calls(), [Call::Recycle]);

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
		wallet.entry(3, 0);
		wallet.entry(3, 1);
		let payment = Payment::begin(wallet, 16);
		assert_eq!(payment.calls(), [PAY_OUT, PAY_OUT], "one unload per ring");
		payment.set_status(0, "FINALIZED_SUCCESS", None);
		payment.set_status(1, "FAILURE", Some(failure));

		payment.resume();

		assert_eq!(payment.calls().len(), 2, "{failure}");
		assert_eq!(payment.end(), Some(OperationEnd::Failed), "{failure}");
		assert_eq!(offboarded(&payment.wallet.view(), &key()), 8, "{failure}");
		assert!(payment.resume().is_empty(), "nothing runs after the end");
	}
}

/// The sweep or another payment can take a coin first. The money then comes back as
/// an entry or not at all, and less than the amount never leaves.
#[test]
fn entries_that_another_operation_took_are_waited_for() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(3, 0);
	let taken = wallet.entry(2, 1);
	let engine = unbuilt_engine(wallet.db.clone());
	let other = OpKey { scope: b"p".to_vec(), id: [2; 32] };
	let spend = vec![RecordAssets { inputs: vec![taken], ..RecordAssets::default() }];
	let record = register_rows(&engine, &other, Admission::Ordinary, spend).unwrap()[0];
	assert_eq!(phase_of(&wallet, 12), Phase::Wait(StepWait::NextRun));

	set_status(&wallet.db, record, "FINALIZED_SUCCESS", None);

	assert_eq!(phase_of(&wallet, 12), Phase::Failed);
}

/// C2 gives up what is not sent yet. What was sent can still land, so the end comes
/// after its result.
#[test]
fn a_cancelled_payment_ends_once_nothing_of_it_is_open() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.coin(4);
	let payment = Payment::begin(wallet, 10);
	payment.set_status(0, "PENDING", None);
	let cancel = |tx: &rusqlite::Transaction<'_>| operation::request_cancel(tx, &key());
	block_on(payment.wallet.db.write(cancel)).unwrap().unwrap();
	payment.resume();
	assert_eq!(payment.end(), None);

	payment.set_status(0, "FAILURE", Some("ABANDONED"));
	payment.resume();

	assert_eq!(payment.end(), Some(OperationEnd::Cancelled));
}

#[test]
fn the_value_offboarded_is_the_inputs_less_their_reloaded_change() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());
	wallet.entry(3, 0);
	wallet.entry(2, 1);
	let payment = Payment::begin(wallet, 10);
	assert_eq!(payment.records().len(), 2);
	for index in 0..2 {
		payment.set_status(index, "FINALIZED_SUCCESS", None);
	}
	assert_eq!(offboarded(&payment.wallet.view(), &key()), 10, "8 and 4 less 2 of change");
}
