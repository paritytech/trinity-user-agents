use truapi_worker::EngineUsage;

use super::UsageLog;

fn usage(memory_bytes: u64, deepest_call: u32) -> EngineUsage {
	EngineUsage { memory_bytes, memory_limit_bytes: 136 << 20, deepest_call, call_limit: 8000 }
}

/// A worker takes thousands of turns, and the limits are set from the peaks, so the log
/// has to carry every step of growth and the final peak without a line per turn.
#[test]
fn a_reading_is_logged_when_it_grew_a_step_and_once_more_when_the_worker_ended() {
	let mut log = UsageLog::default();
	let megabyte = 1 << 20;

	let logged = [
		log.grown(usage(5 * megabyte, 100)),
		log.grown(usage(9 * megabyte - 1, 599)),
		log.grown(usage(9 * megabyte, 599)),
		log.grown(usage(9 * megabyte, 1098)),
		log.grown(usage(9 * megabyte, 1099)),
		log.grown(usage(9 * megabyte, 1100)),
		log.unlogged(),
		log.unlogged(),
	];

	assert_eq!(
		logged,
		[
			Some(usage(5 * megabyte, 100)),
			None,
			Some(usage(9 * megabyte, 599)),
			None,
			Some(usage(9 * megabyte, 1099)),
			None,
			Some(usage(9 * megabyte, 1100)),
			None,
		]
	);
}
