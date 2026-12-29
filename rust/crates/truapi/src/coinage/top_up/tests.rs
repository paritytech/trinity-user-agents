use core::pin::pin;
use std::sync::Arc;

use futures::{channel::oneshot, executor::block_on, poll};

use super::*;
use crate::{
	coinage::{
		ChainParams, PrivacyPolicy, ledger,
		operation::{self, Begun, OperationEnd, Retry, StepWait},
		planned_step::StepRunner,
		planning::LARGEST_TOP_UP_CENTS,
		record_params::{Call, RecordParams},
		start::{StartContext, StartError},
		testing::{
			ENTROPY, FakeChain, NOW, TestWallet, chain_params, set_status, tracker_knowing,
			unbuilt_engine,
		},
		tokens::UnloadQuotaTracker,
	},
	durable::DurableTxEngine,
};

/// The account that pays.
const PAYER: AccountId32 = AccountId32([5; 32]);

/// The external asset's units in one cent on the test chain.
const CENT: u128 = 10_000;

/// When the top-ups here start no further step.
const DEADLINE: u64 = NOW + 3_600;

fn key() -> OpKey {
	OpKey { scope: b"product".to_vec(), id: [1; 32] }
}

fn top_up(amount: u64) -> TopUp {
	TopUp { from: PAYER, amount, into: PurseId::MAIN }
}

/// A wallet with a top-up, and the chain that holds the money of its payer.
struct Bench {
	wallet: TestWallet,
	chain: FakeChain,
	engine: Arc<DurableTxEngine>,
	/// A top-up needs no token, so nothing is known and nothing may be read.
	quota_tracker: UnloadQuotaTracker,
}

impl Bench {
	fn begin(amount: u64) -> Self {
		let wallet = TestWallet::new(PrivacyPolicy::fastest());
		let begun = block_on(begin(&wallet.db, &key(), &top_up(amount), DEADLINE)).unwrap();
		assert_eq!(begun, Begun::New);
		let engine = unbuilt_engine(wallet.db.clone());
		let quota_tracker = tracker_knowing(None, []);
		Self { wallet, chain: FakeChain::default(), engine, quota_tracker }
	}

	/// Sets what the payer holds, in cents.
	fn set_funds(&self, cents: u128) {
		self.chain.best_state.funds.lock().insert(PAYER.0, cents * CENT);
	}

	fn context<'a>(&'a self, params: &'a ChainParams) -> StartContext<'a> {
		let Self { engine, quota_tracker, .. } = self;
		StartContext { engine, quota_tracker, params, entropy: &ENTROPY }
	}

	/// Runs the next step of every open top-up, as each block does.
	fn run_at(&self, now: u64) {
		block_on(self.resume(now));
	}

	async fn resume(&self, now: u64) {
		let params = chain_params();
		let (context, store) = (self.context(&params), &self.wallet.db);
		let view = store.read(ledger::snapshot).await.unwrap();
		let runner = StepRunner { context: &context, store, view: &view, now };
		resume_due(&runner, &self.chain).await.unwrap();
	}

	/// The value of each registered load, in cents.
	fn loads(&self) -> Vec<u64> {
		let view = self.wallet.view();
		let key = key();
		let records = view.registrations().operation_records(&key);
		records.map(|facts| loaded_value(facts, &view)).collect()
	}

	/// Gives the load at `index` a status.
	fn set_status(&self, index: usize, status: &'static str, failure: Option<&'static str>) {
		let view = self.wallet.view();
		let record = view.registrations().operation_records(&key()).nth(index).unwrap().record;
		set_status(&self.wallet.db, record, status, failure);
	}

	fn end(&self) -> Option<OperationEnd> {
		self.wallet.view().operation(&key()).unwrap().end
	}
}

#[test]
fn a_covered_top_up_is_loaded_at_once_until_its_deadline() {
	let bench = Bench::begin(13);
	bench.set_funds(13);

	bench.run_at(NOW);

	let (view, key) = (bench.wallet.view(), key());
	let load = view.registrations().operation_records(&key).next().unwrap();
	let params = RecordParams::unbuilt(Call::Load(PAYER), Retry::Until(DEADLINE));
	assert_eq!(load.params(), Some(params));
	assert_eq!(bench.loads(), [13]);
	bench.set_status(0, "FINALIZED_SUCCESS", None);
	bench.run_at(NOW + 60);
	assert_eq!(bench.end(), Some(OperationEnd::Done));
	assert_eq!(bench.loads(), [13], "nothing is loaded twice");
}

/// The caller runs the first step itself, and the next block runs every open top-up. The
/// payer holds enough for both, and a load has no input that would refuse the second one.
#[test]
fn a_top_up_is_loaded_once_when_two_runs_plan_it_at_the_same_time() {
	let bench = Bench::begin(13);
	bench.set_funds(26);
	let params = chain_params();
	let context = bench.context(&params);
	let (open_gate, gate) = oneshot::channel();
	*bench.chain.next_funds_read_gate.lock() = Some(gate);

	block_on(async {
		let key = key();
		let mut first = pin!(advance(&context, &bench.wallet.db, &bench.chain, &key, NOW));
		while bench.chain.next_funds_read_gate.lock().is_some() {
			assert!(poll!(first.as_mut()).is_pending(), "the step reads the funds");
			std::thread::yield_now();
		}
		bench.resume(NOW).await;
		open_gate.send(()).unwrap();
		first.await.unwrap();
	});

	assert_eq!(bench.loads(), [13]);
}

/// The account is a little short. Both apps wait half a minute for a transfer that is
/// still on its way, and then load what is there instead of nothing.
#[test]
fn a_short_top_up_loads_the_largest_entries_it_covers_and_the_rest_later() {
	let bench = Bench::begin(13);
	bench.set_funds(6);
	bench.run_at(NOW);
	bench.run_at(NOW + 29);
	assert_eq!(bench.loads(), [0; 0], "the rest may still come");

	bench.run_at(NOW + 30);
	assert_eq!(bench.loads(), [5], "6 cents pay for 4 and 1, not for 8");

	bench.set_funds(8);
	bench.run_at(NOW + 31);
	assert_eq!(bench.loads(), [5], "the first load is still open");
	bench.set_status(0, "FINALIZED_SUCCESS", None);
	bench.run_at(NOW + 32);
	assert_eq!(bench.loads(), [5, 8]);
}

#[test]
fn a_waiting_top_up_goes_on_as_soon_as_the_whole_amount_is_there() {
	let bench = Bench::begin(8);
	bench.set_funds(7);
	bench.run_at(NOW);
	bench.set_funds(8);

	bench.run_at(NOW + 1);

	assert_eq!(bench.loads(), [8]);
	assert_eq!(bench.wallet.view().operation(&key()).unwrap().step_wait, None);
}

/// Nothing the account holds pays for an entry, so the step waits again.
#[test]
fn a_top_up_without_any_money_waits_on() {
	let bench = Bench::begin(8);
	bench.run_at(NOW);
	bench.run_at(NOW + 30);

	let operation = bench.wallet.view().operation(&key()).cloned().unwrap();
	assert_eq!(operation.step_wait, Some(StepWait::Until(NOW + 60)));
	assert_eq!(operation.end, None);
}

/// Its caller has written the top-up off by then, so the account must not pay any
/// more.
#[test]
fn a_top_up_starts_no_step_after_its_deadline() {
	let bench = Bench::begin(13);
	bench.set_funds(5);
	bench.run_at(NOW);
	bench.run_at(NOW + 30);
	bench.set_status(0, "FINALIZED_SUCCESS", None);
	bench.set_funds(8);

	bench.run_at(DEADLINE + 1);

	assert_eq!(bench.loads(), [5]);
	assert_eq!(bench.end(), Some(OperationEnd::Failed), "it ends partly loaded");
}

/// The policy of the load has retried it until it gave up. A second one would start
/// the same tries again.
#[test]
fn a_load_that_was_given_up_is_not_registered_again() {
	let bench = Bench::begin(13);
	bench.set_funds(13);
	bench.run_at(NOW);
	bench.set_status(0, "FAILURE", Some("ABANDONED"));

	bench.run_at(NOW + 60);

	assert_eq!(bench.loads(), [13]);
	assert_eq!(bench.end(), Some(OperationEnd::Failed));
}

/// One load holds ten entries. The balance of an account that cannot be read says
/// nothing about it.
#[test]
fn a_top_up_waits_while_its_account_cannot_be_read() {
	let bench = Bench::begin(4_095);
	bench.set_funds(4_095);
	bench.chain.failing.store(true, core::sync::atomic::Ordering::SeqCst);
	bench.run_at(NOW);
	assert_eq!(bench.wallet.view().operation(&key()).unwrap().step_wait, None);

	bench.chain.failing.store(false, core::sync::atomic::Ordering::SeqCst);
	bench.run_at(NOW + 1);

	assert_eq!(bench.loads(), [4_092, 3], "twelve entries, ten per load");
}

#[test]
fn a_cancelled_top_up_ends_without_a_further_step() {
	let bench = Bench::begin(8);
	bench.set_funds(8);
	let cancel = |tx: &rusqlite::Transaction<'_>| operation::request_cancel(tx, &key());
	block_on(bench.wallet.db.write_interactive(cancel)).unwrap();

	bench.run_at(NOW);

	assert_eq!(bench.loads(), [0; 0]);
	assert_eq!(bench.end(), Some(OperationEnd::Cancelled));
}

/// A product repeats its call after a crash, and the hour it asks for ends later then.
#[test]
fn a_repeated_top_up_joins_and_keeps_its_deadline() {
	let bench = Bench::begin(8);
	let begin_again =
		|amount| block_on(begin(&bench.wallet.db, &key(), &top_up(amount), DEADLINE + 60));

	assert_eq!(begin_again(8).unwrap(), Begun::Existing);
	assert!(matches!(begin_again(9), Err(StartError::KeyReused)));
	assert_eq!(bench.wallet.view().operation(&key()).unwrap().deadline, Some(DEADLINE));
}

/// Dividing an absurdly large amount into entries would exhaust the memory. It has to
/// be refused before the top-up is recorded, because later steps divide it again.
#[test]
fn a_top_up_above_the_largest_one_is_not_recorded() {
	let wallet = TestWallet::new(PrivacyPolicy::fastest());

	let refused = block_on(begin(&wallet.db, &key(), &top_up(LARGEST_TOP_UP_CENTS + 1), DEADLINE));

	assert!(matches!(refused, Err(StartError::AmountTooLarge { .. })));
	assert!(wallet.view().operation(&key()).is_none());
}
