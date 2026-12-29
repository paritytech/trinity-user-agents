use core::{
	cell::Cell,
	pin::{Pin, pin},
};
use std::sync::Arc;

use futures::FutureExt;

use super::*;
use crate::{
	coinage::{
		ledger::ReadFailed,
		testing::{ScriptedQuotaSource, chain_params, quota_at, quota_without_membership},
		tokens::UnloadQuota,
	},
	time::ManualTimer,
};

const DAY: u64 = 86_400;

/// An hour before the end of period 3 of the fixture's one-day periods.
const NOW: u64 = 4 * DAY - 3_600;

/// The background read over a chain with scripted answers, at a clock that the test moves.
struct Bench {
	chain: Arc<ScriptedQuotaSource>,
	tracker: UnloadQuotaTracker,
	timer: ManualTimer,
	now: Cell<u64>,
	is_layer_started: Cell<bool>,
}

impl Bench {
	fn new(answers: impl IntoIterator<Item = Result<UnloadQuota, ReadFailed>>) -> Self {
		let chain = ScriptedQuotaSource::new(answers);
		let tracker = UnloadQuotaTracker::new(chain.clone());
		let (now, is_layer_started) = (Cell::new(NOW), Cell::new(true));
		Self { chain, tracker, timer: ManualTimer::default(), now, is_layer_started }
	}

	fn keep_quota_known(&self) -> impl Future<Output = ()> {
		let params = || self.is_layer_started.get().then(chain_params);
		keep_quota_known(&self.tracker, &self.timer, || self.now.get(), params)
	}

	/// Moves the clock to `now` and lets `job` run until it sleeps again.
	fn run_until(&self, now: u64, job: &mut Pin<&mut impl Future<Output = ()>>) {
		self.timer.advance(Duration::from_secs(now - self.now.get()));
		self.now.set(now);
		// The scripted chain answers a read only at the second poll.
		for _ in 0..5 {
			assert_eq!(job.as_mut().now_or_never(), None, "the job never ends");
		}
	}
}

/// The first payment of a day has to know whether a token is free. The chain is not read
/// again before the next day.
#[test]
fn the_quota_is_read_at_the_start_and_at_the_beginning_of_each_period() {
	let bench = Bench::new([Ok(quota_at(NOW, 20)), Ok(quota_at(4 * DAY, 20))]);
	let mut job = pin!(bench.keep_quota_known());
	let params = chain_params();

	bench.run_until(NOW, &mut job);
	assert_eq!(bench.tracker.known_quota(NOW, &params), Some(quota_at(NOW, 20)));
	for minute in 1..60 {
		bench.run_until(NOW + minute * 60, &mut job);
	}
	assert_eq!(bench.chain.reads(), [3], "the quota of the day is known");

	bench.run_until(4 * DAY, &mut job);
	assert_eq!(bench.tracker.known_quota(4 * DAY, &params), Some(quota_at(4 * DAY, 20)));
	assert_eq!(bench.chain.reads(), [3, 4]);
}

/// The look at the quota comes at the first second of a period, also when the last one was
/// only half a minute before.
#[test]
fn a_new_period_is_not_waited_for_a_minute_too_long() {
	let half_a_minute_before = 4 * DAY - 30;
	let bench = Bench::new([Ok(quota_at(half_a_minute_before, 20)), Ok(quota_at(4 * DAY, 20))]);
	bench.now.set(half_a_minute_before);
	let mut job = pin!(bench.keep_quota_known());
	bench.run_until(half_a_minute_before, &mut job);

	bench.run_until(4 * DAY, &mut job);

	assert_eq!(bench.chain.reads(), [3, 4]);
}

/// The app starts without a connection. The quota has to be known soon after it is back, and
/// not only the next day.
#[test]
fn a_failed_early_read_is_repeated_after_a_minute() {
	let bench = Bench::new([Err(ReadFailed), Ok(quota_at(NOW, 20))]);
	let mut job = pin!(bench.keep_quota_known());

	bench.run_until(NOW, &mut job);
	bench.run_until(NOW + 59, &mut job);
	assert_eq!(bench.chain.reads(), [3], "it does not ask without a pause");

	bench.run_until(NOW + 60, &mut job);
	assert_eq!(bench.chain.reads(), [3, 3]);
}

/// Without the parameters of the chain nobody knows how long a period is.
#[test]
fn nothing_is_read_before_the_layer_has_started() {
	let bench = Bench::new([Ok(quota_at(NOW, 20))]);
	bench.is_layer_started.set(false);
	let mut job = pin!(bench.keep_quota_known());
	bench.run_until(NOW, &mut job);
	assert_eq!(bench.chain.reads(), [0; 0]);

	bench.is_layer_started.set(true);
	bench.run_until(NOW + 60, &mut job);

	assert_eq!(bench.chain.reads(), [3]);
}

/// A new user joins a ring some minutes after the first start. If the first answer stood for
/// the whole day, their coins would not be recycled before the next one.
#[test]
fn a_user_in_no_ring_is_looked_for_again_after_an_hour() {
	let start = 3 * DAY;
	let bench = Bench::new([Ok(quota_without_membership()), Ok(quota_at(start, 20))]);
	bench.now.set(start);
	let mut job = pin!(bench.keep_quota_known());
	bench.run_until(start, &mut job);

	for minute in 1..60 {
		bench.run_until(start + minute * 60, &mut job);
	}
	assert_eq!(bench.chain.reads(), [3], "it does not ask every minute");
	bench.run_until(start + 3_600, &mut job);

	assert_eq!(
		bench.tracker.known_quota(start + 3_600, &chain_params()),
		Some(quota_at(start, 20))
	);
	for minute in 61..130 {
		bench.run_until(start + minute * 60, &mut job);
	}
	assert_eq!(bench.chain.reads(), [3, 3], "a member is not looked for");
}
