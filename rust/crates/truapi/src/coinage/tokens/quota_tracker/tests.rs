use core::{iter, pin::pin};

use futures::{FutureExt, channel::oneshot, executor::block_on, future::pending, join};

use super::*;
use crate::{
	coinage::{
		PrivacyPolicy,
		testing::{
			ScriptedQuotaSource, chain_params, quota_with_used, quota_without_membership,
			store_with_policy, unused_quota, view,
		},
	},
	runtime::personhood::PersonhoodCollection,
	store::Db,
};

const DAY: u64 = 86_400;

/// A time in period 3 of the fixture's one-day periods.
const NOW: u64 = 3 * DAY + 100;

/// A chain that never answers.
struct SilentChain;

#[async_trait::async_trait]
impl UnloadQuotaSource for SilentChain {
	async fn read_quota(
		&self,
		_: u32,
		_: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		pending().await
	}
}

/// A chain that answers with the quota that a test sends.
struct GatedChain(AsyncMutex<oneshot::Receiver<UnloadQuota>>);

#[async_trait::async_trait]
impl UnloadQuotaSource for GatedChain {
	async fn read_quota(
		&self,
		_: u32,
		_: Option<HashAndNumber>,
	) -> Result<UnloadQuota, ReadFailed> {
		(&mut *self.0.lock().await).await.map_err(|_| ReadFailed)
	}
}

/// The quota of period 3 for a member of People who has used the first `count` of 20
/// tokens.
fn quota_after_uses(count: u32) -> UnloadQuota {
	quota_with_used(PersonhoodCollection::People, 20, 0..count)
}

fn next_period_quota() -> UnloadQuota {
	UnloadQuota { period: 4, ..unused_quota(20) }
}

fn ask(tracker: &UnloadQuotaTracker, now: u64) -> Option<UnloadQuota> {
	block_on(tracker.current_quota(now, &chain_params()))
}

/// Asks twice at once, so that the second question waits for the read of the first.
fn ask_twice_at_once(tracker: &UnloadQuotaTracker) -> (Option<UnloadQuota>, Option<UnloadQuota>) {
	let params = chain_params();
	let questions =
		async { join!(tracker.current_quota(NOW, &params), tracker.current_quota(NOW, &params)) };
	block_on(questions)
}

#[test]
fn one_read_answers_every_question_of_a_period() {
	let chain = ScriptedQuotaSource::new([Ok(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	let (first, second) = ask_twice_at_once(&tracker);
	assert_eq!(first, Some(unused_quota(20)));
	assert_eq!(second, Some(unused_quota(20)), "it was asked during the read");
	let last_second = 4 * DAY - 1;
	assert_eq!(ask(&tracker, last_second), Some(unused_quota(20)));
	assert_eq!(chain.reads(), [3]);
}

#[test]
fn a_new_period_reads_again() {
	let chain = ScriptedQuotaSource::new([Ok(quota_after_uses(20)), Ok(next_period_quota())]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(ask(&tracker, 4 * DAY), Some(next_period_quota()));
	assert_eq!(chain.reads(), [3, 4]);
}

/// The quota of the day before says nothing about today, so a failed read must not
/// fall back to it.
#[test]
fn a_failed_read_leaves_no_answer_and_the_next_question_reads_again() {
	let chain = ScriptedQuotaSource::new([
		Ok(quota_after_uses(20)),
		Err(ReadFailed),
		Ok(next_period_quota()),
	]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(ask(&tracker, 4 * DAY), None);
	assert_eq!(ask(&tracker, 4 * DAY), Some(next_period_quota()));
	assert_eq!(chain.reads(), [3, 4, 4]);
}

/// The connection can come back meanwhile, so a failed read says nothing about the next.
#[test]
fn a_question_that_waited_for_a_failed_read_reads_again() {
	let chain = ScriptedQuotaSource::new([Err(ReadFailed), Ok(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	assert_eq!(ask_twice_at_once(&tracker), (None, Some(unused_quota(20))));
	assert_eq!(chain.reads(), [3, 3]);
}

/// Five payments that are refused at once would otherwise read the same tokens five
/// times, one after the other.
#[test]
fn of_two_requests_for_a_newer_quota_only_one_reads() {
	let used_up = quota_after_uses(20);
	let chain = ScriptedQuotaSource::new([Ok(used_up.clone()), Ok(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);

	let (first, second) =
		block_on(async { join!(tracker.read_again(&used_up), tracker.read_again(&used_up)) });

	assert_eq!(first, unused_quota(20));
	assert_eq!(second, unused_quota(20));
	assert_eq!(chain.reads(), [3, 3]);
}

/// A payment starts with what is known. If it waited for a read without a connection, it
/// would be lost when the user closes the app meanwhile.
#[test]
fn the_known_quota_is_answered_without_a_read_also_while_one_runs() {
	let tracker = UnloadQuotaTracker::new(Arc::new(SilentChain));
	let params = chain_params();
	assert_eq!(tracker.known_quota(NOW, &params), None);
	tracker.record_build(unused_quota(20), &[]);
	let outdated = unused_quota(20);
	let mut running_read = pin!(tracker.read_again(&outdated));
	assert_eq!(running_read.as_mut().now_or_never(), None, "the chain does not answer");

	assert_eq!(tracker.known_quota(NOW, &params), Some(unused_quota(20)));
	assert_eq!(tracker.known_quota(4 * DAY, &params), None);
}

/// The start of a payment may not wait without end.
#[test]
fn a_read_without_an_answer_ends_at_the_time_limit() {
	let tracker = UnloadQuotaTracker {
		start_time_limit: Duration::ZERO,
		..UnloadQuotaTracker::new(Arc::new(SilentChain))
	};
	assert_eq!(ask(&tracker, NOW), None);
}

/// The claims of a round would wait for the read of somebody else. And what the build picked
/// is not on chain yet, so the slower read would show its tokens as free again.
#[test]
fn a_build_is_recorded_during_a_read_which_does_not_replace_it() {
	let (answer, gate) = oneshot::channel();
	let tracker = UnloadQuotaTracker::new(Arc::new(GatedChain(AsyncMutex::new(gate))));
	let params = chain_params();
	let mut question = pin!(tracker.current_quota(NOW, &params));
	assert_eq!(question.as_mut().now_or_never(), None, "the chain has not answered");

	tracker.record_build(quota_after_uses(5), &[]);
	answer.send(unused_quota(20)).unwrap();

	assert_eq!(block_on(question), Some(quota_after_uses(5)));
	assert_eq!(tracker.known_quota(NOW, &params), Some(quota_after_uses(5)));
}

/// A payment was about to be refused, and its own read got no answer. The build of another
/// payment has shown meanwhile that tokens are free.
#[test]
fn a_failed_question_takes_what_a_build_recorded_meanwhile() {
	let (answer, gate) = oneshot::channel::<UnloadQuota>();
	let tracker = UnloadQuotaTracker::new(Arc::new(GatedChain(AsyncMutex::new(gate))));
	let used_up = quota_after_uses(20);
	tracker.record_build(used_up.clone(), &[]);
	let mut question = pin!(tracker.read_again(&used_up));
	assert_eq!(question.as_mut().now_or_never(), None, "the chain has not answered");

	tracker.record_build(quota_after_uses(5), &[]);
	drop(answer);

	assert_eq!(block_on(question), quota_after_uses(5));
}

/// Someone who has used all tokens of a LitePerson becomes a member of People. The kept
/// quota would refuse each payment from vouchers for the rest of the day.
#[test]
fn reading_again_replaces_a_quota_that_is_out_of_date() {
	let used_up = quota_with_used(PersonhoodCollection::LitePeople, 20, 0..20);
	let chain = ScriptedQuotaSource::new([Ok(used_up.clone()), Ok(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(block_on(tracker.read_again(&used_up)), unused_quota(20));
	assert_eq!(ask(&tracker, NOW), Some(unused_quota(20)));
	assert_eq!(chain.reads(), [3, 3]);
}

/// The kept quota shows too few tokens, and the connection is gone. If the answer became
/// unknown, the payment would be accepted without a token and wait for hours.
#[test]
fn a_failed_second_read_keeps_the_quota_of_the_period() {
	let chain = ScriptedQuotaSource::new([Ok(quota_after_uses(20)), Err(ReadFailed)]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	assert_eq!(block_on(tracker.read_again(&quota_after_uses(20))), quota_after_uses(20));
	assert_eq!(ask(&tracker, NOW), Some(quota_after_uses(20)));
	assert_eq!(chain.reads(), [3, 3]);
}

/// The chain has answered, so this is not the same as a quota that is not known.
#[test]
fn that_no_ring_holds_the_user_is_a_known_answer() {
	let chain = ScriptedQuotaSource::new([Ok(quota_without_membership())]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	assert_eq!(ask(&tracker, NOW), Some(quota_without_membership()));
	assert_eq!(ask(&tracker, NOW), Some(quota_without_membership()));
	assert_eq!(chain.reads(), [3]);
}

/// Another phone with the same seed used tokens since the first question.
#[test]
fn what_a_build_read_answers_the_next_question() {
	let chain = ScriptedQuotaSource::new([Ok(unused_quota(20))]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, NOW);
	tracker.record_build(quota_after_uses(5), &[]);
	assert_eq!(ask(&tracker, NOW), Some(quota_after_uses(5)));
	assert_eq!(chain.reads(), [3]);
}

#[test]
fn a_build_that_began_the_day_before_does_not_replace_the_quota_of_today() {
	let chain = ScriptedQuotaSource::new([Ok(next_period_quota())]);
	let tracker = UnloadQuotaTracker::new(chain.clone());
	ask(&tracker, 4 * DAY);
	tracker.record_build(unused_quota(20), &[]);
	assert_eq!(ask(&tracker, 4 * DAY), Some(next_period_quota()));
	assert_eq!(chain.reads(), [4]);
}

/// An unload that was built and failed on chain waits to be built again, and its
/// record no longer blocks the token. The chain used it, so a send that counted on
/// it would find one token too few.
#[test]
fn a_token_of_an_ended_attempt_is_not_free_until_the_next_read() {
	let tracker = UnloadQuotaTracker::new(ScriptedQuotaSource::new(iter::empty()));
	let without_records = store_with_policy(PrivacyPolicy::fastest());
	let first_free = || first_free_slot(&tracker, &without_records);

	let picked = unused_quota(20).free_tokens(&view(&without_records)).next().unwrap();
	tracker.record_build(unused_quota(20), &[picked]);
	assert_eq!(first_free(), Some(1));

	tracker.record_build(unused_quota(20), &[]);
	assert_eq!(first_free(), Some(0), "the attempt expired and never reached the chain");
}

fn first_free_slot(tracker: &UnloadQuotaTracker, db: &Db) -> Option<u32> {
	let quota = ask(tracker, NOW)?;
	quota.free_tokens(&view(db)).next().map(|token| token.slot)
}
