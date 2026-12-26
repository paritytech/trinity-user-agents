//! The worker's suites with QuickJS in its wasm sandbox.

use std::io;

use truapi_worker::{ScriptWorker, Trap, WorkerHost, WorkerLimits, WorkerScript, WorkerStop};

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
