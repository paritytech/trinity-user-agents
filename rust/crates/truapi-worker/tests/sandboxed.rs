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
/// of the app's thread.
#[test]
fn a_script_that_recurses_without_end_ends_its_worker_with_a_trap() {
	let running = script_worker::run(
		&[("worker.js", "const recurse = () => recurse() + 1; recurse();")],
		script_worker::limits(),
	);

	assert_eq!(running.stop_reason(), WorkerStop::Trapped(Trap::StackExhausted));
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
