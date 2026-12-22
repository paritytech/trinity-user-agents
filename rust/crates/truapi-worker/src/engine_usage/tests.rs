use super::EngineUsage;

#[test]
fn a_reading_reads_as_sizes_against_their_limits() {
	let usage = EngineUsage {
		memory_bytes: (37 << 20) + (1 << 19),
		memory_limit_bytes: 136 << 20,
		deepest_call: 2950,
		call_limit: 8000,
	};

	assert_eq!(
		usage.to_string(),
		"the worker's memory reached 37.5 of 136.0 MiB, and its calls nested 2950 deep of 8000"
	);
}
