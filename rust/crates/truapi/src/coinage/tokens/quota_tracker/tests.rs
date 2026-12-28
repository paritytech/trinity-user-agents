use core::iter;
use std::collections::VecDeque;

use futures::{executor::block_on, join};

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy, Snapshot,
		ledger::snapshot,
		testing::{chain_params, store_with_policy, unused_quota},
	},
	store::Db,
};

const DAY: u64 = 86_400;

/// A time in period 3 of the fixture's one-day periods.
const NOW: u64 = 3 * DAY + 100;

/// A chain that gives the scripted answers in their order, and notes the period of
/// each read.
struct ScriptedChain {
	answers: std::sync::Mutex<VecDeque<Option<UnloadQuota>>>,
	reads: std::sync::Mutex<Vec<u32>>,
}

impl ScriptedChain {
	fn new(answers: impl IntoIterator<Item = Option<UnloadQuota>>) -> Arc<Self> {
		let answers = std::sync::Mutex::new(answers.into_iter().collect());
		Arc::new(Self { answers, reads: std::sync::Mutex::default() })
	}

	/// The periods that were read, in order.
	fn reads(&self) -> Vec<u32> {
		self.reads.lock().unwrap().clone()
	}
}

#[async_trait::async_trait]
impl UnloadQuotaSource for ScriptedChain {
	async fn read_quota(&self, period: u32) -> Option<UnloadQuota> {
		self.reads.lock().unwrap().push(period);
		tokio::task::yield_now().await;
		self.answers.lock().unwrap().pop_front().expect("no read more than scripted")
	}
}

fn quota_with_used(used: impl IntoIterator<Item = u32>) -> UnloadQuota {
	UnloadQuota { used: used.into_iter().collect(), ..unused_quota(20) }
}

fn next_period_quota() -> UnloadQuota {
	UnloadQuota { period: 4, ..unused_quota(20) }
}

fn ask(tracker: &UnloadQuotaTracker, now: u64) -> Option<UnloadQuota> {
	block_on(tracker.current_quota(now, &chain_params()))
}

#[test]
fn one_read_answers_every_question_of_a_period() {
	let chain = ScriptedChain::new([Some(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	let params = chain_params();
	let questions =
		async { join!(tracker.current_quota(NOW, &params), tracker.current_quota(NOW, &params)) };
	let (first, second) = block_on(questions);
	assert_eq!(first, Some(unused_quota(20)));
	assert_eq!(second, Some(unused_quota(20)), "it was asked during the read");
	let last_second = 4 * DAY - 1;
	assert_eq!(ask(&tracker, last_second), Some(unused_quota(20)));
	assert_eq!(chain.reads(), [3]);
}

#[test]
fn a_new_period_reads_again() {
	let chain = ScriptedChain::new([Some(quota_with_used(0..20)), Some(next_period_quota())]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(ask(&tracker, 4 * DAY), Some(next_period_quota()));
	assert_eq!(chain.reads(), [3, 4]);
}

/// The quota of the day before says nothing about today, so a failed read must not
/// fall back to it.
#[test]
fn a_failed_read_leaves_no_answer_and_the_next_question_reads_again() {
	let chain =
		ScriptedChain::new([Some(quota_with_used(0..20)), None, Some(next_period_quota())]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(ask(&tracker, 4 * DAY), None);
	assert_eq!(ask(&tracker, 4 * DAY), Some(next_period_quota()));
	assert_eq!(chain.reads(), [3, 4, 4]);
}

/// Another phone with the same seed used tokens since the first question.
#[test]
fn what_a_build_read_answers_the_next_question() {
	let chain = ScriptedChain::new([Some(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	block_on(tracker.record_build(quota_with_used(0..5), &[]));
	assert_eq!(ask(&tracker, NOW), Some(quota_with_used(0..5)));
	assert_eq!(chain.reads(), [3]);
}

/// An unload that was built and failed on chain waits to be built again, and its
/// record no longer blocks the token. The chain used it, so a send that counted on
/// it would find one token too few.
#[test]
fn a_token_of_an_ended_attempt_is_not_free_until_the_next_read() {
	let tracker = UnloadQuotaTracker::new(ScriptedChain::new(iter::empty()));
	let without_records = store_with_policy(PrivacyPolicy::fastest());
	let first_free = || first_free_slot(&tracker, &without_records);

	let picked = unused_quota(20).free_tokens(&view(&without_records)).next().unwrap();
	block_on(tracker.record_build(unused_quota(20), &[picked]));
	assert_eq!(first_free(), Some(1));

	block_on(tracker.record_build(unused_quota(20), &[]));
	assert_eq!(first_free(), Some(0), "the attempt expired and never reached the chain");
}

fn first_free_slot(tracker: &UnloadQuotaTracker, db: &Db) -> Option<u32> {
	let quota = ask(tracker, NOW)?;
	quota.free_tokens(&view(db)).next().map(|token| token.slot)
}

fn view(db: &Db) -> Snapshot {
	block_on(db.read(snapshot)).unwrap()
}
