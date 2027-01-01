//! The worker's suites with QuickJS in its wasm sandbox.

use std::io;

use truapi_worker::{
	LogLevel, ScriptWorker, Trap, WorkerHost, WorkerLimits, WorkerScript, WorkerStop,
};

fn start_worker<H: WorkerHost>(
	script: WorkerScript,
	limits: WorkerLimits,
	host: H,
) -> io::Result<ScriptWorker> {
	ScriptWorker::start_sandboxed(script, limits, host)
}

#[path = "suites/replay.rs"]
mod replay;
#[path = "suites/script_worker.rs"]
mod script_worker;

/// QuickJS cannot measure its own stack inside wasm, so the sandbox counts calls. A script
/// that recurses without end must end its worker there, and must not overflow the stack
/// of the app's thread. The worker still reports how deep it got, which is how a limit
/// that is too low for a real script is found.
#[test]
fn a_script_that_recurses_without_end_ends_its_worker_with_a_trap() {
	let running = script_worker::run(
		&[("worker.js", "const recurse = () => recurse() + 1; recurse();")],
		script_worker::limits(),
	);

	let reason = running.stop_reason();
	let deepest_calls: Vec<u32> =
		running.into_usages().iter().map(|usage| usage.deepest_call).collect();

	assert_eq!(
		(reason, matches!(deepest_calls[..], [8000 | 8001])),
		(WorkerStop::Trapped(Trap::StackExhausted), true),
		"the deepest calls reported were {deepest_calls:?}"
	);
}

/// The limits on a worker's memory and on the nesting of its calls are set from what
/// workers reach, so the readings have to follow what the script did. The module
/// starts with under 5 MiB, and an idle turn nests under 200 calls.
#[test]
fn a_worker_reports_how_far_its_memory_grew_and_how_deep_its_calls_nested() {
	let running = script_worker::run(
		&[
			("report.js", script_worker::REPORT),
			(
				"worker.js",
				r#"
				import { report } from "./report.js";
				const dive = (left) => (left === 0 ? 0 : dive(left - 1) + 1);
				setTimeout(() => {
					dive(1000);
					globalThis.kept = new Uint8Array(4 << 20).fill(1);
					report("grown");
				}, 0);
				"#,
			),
		],
		script_worker::limits(),
	);
	assert_eq!(running.next_report(), "grown");

	let readings = running.into_usages();

	let last = readings[readings.len() - 1];
	assert_eq!(
		(
			(1000..1200).contains(&last.deepest_call),
			last.call_limit,
			last.memory_bytes >= 8 << 20,
			last.memory_limit_bytes,
		),
		(true, 8000, true, 44 << 20),
		"the readings were {readings:?}"
	);
}

/// A panic inside the sandbox reaches the host as a trap that names no cause, and the
/// module has no standard error to print to. The log line is all that tells one bug in
/// the engine from another.
#[test]
fn a_panic_in_the_engine_is_logged_before_its_worker_ends() {
	let running = script_worker::run(&[("worker.js", "")], script_worker::limits());
	// The guest's 32-bit address space cannot hold a buffer of this size, so allocating
	// one for the frame panics. The host's copy is never read, so its pages stay unused.
	let frame_past_the_guest_address_space = vec![0; 1 << 31];

	running.worker.deliver(frame_past_the_guest_address_space);

	let (level, line) = running.next_log();
	assert_eq!(
		(level, line.starts_with("the worker engine panicked at "), running.stop_reason()),
		(LogLevel::Error, true, WorkerStop::Trapped(Trap::Unreachable)),
		"the engine logged {line:?}"
	);
}
