use super::{EngineUsage, UsageReport};

fn usage(memory_bytes: u64, deepest_call: u32) -> EngineUsage {
	EngineUsage { memory_bytes, memory_limit_bytes: 136 << 20, deepest_call, call_limit: 8000 }
}

/// A worker takes thousands of turns, and the limits are set from the peaks, so the log
/// has to carry every step of growth and the final peak without a line per turn.
#[test]
fn a_reading_is_reported_when_it_grew_a_step_and_once_more_at_the_end() {
	let mut report = UsageReport::default();
	let megabyte = 1 << 20;

	let reported = [
		report.grown(usage(5 * megabyte, 100)),
		report.grown(usage(5 * megabyte + 1, 349)),
		report.grown(usage(6 * megabyte, 349)),
		report.grown(usage(6 * megabyte, 598)),
		report.grown(usage(6 * megabyte, 599)),
		report.last(usage(6 * megabyte, 600)),
		report.last(usage(6 * megabyte, 600)),
	];

	assert_eq!(
		reported,
		[
			Some(usage(5 * megabyte, 100)),
			None,
			Some(usage(6 * megabyte, 349)),
			None,
			Some(usage(6 * megabyte, 599)),
			Some(usage(6 * megabyte, 600)),
			None,
		]
	);
}

#[test]
fn a_reading_reads_as_sizes_against_their_limits() {
	let line = usage((37 << 20) + (1 << 19), 2950).to_string();

	assert_eq!(
		line,
		"the worker's memory reached 37.5 of 136.0 MiB, and its calls nested 2950 deep of 8000"
	);
}
