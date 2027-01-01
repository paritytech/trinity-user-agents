//! The worker's suites with QuickJS linked into the process.

use std::io;

use truapi_worker::{LogLevel, ScriptWorker, WorkerHost, WorkerLimits, WorkerScript};

fn start_worker<H: WorkerHost>(
	script: WorkerScript,
	limits: WorkerLimits,
	host: H,
) -> io::Result<ScriptWorker> {
	ScriptWorker::start(script, limits, host)
}

#[path = "suites/replay.rs"]
mod replay;
#[path = "suites/script_worker.rs"]
mod script_worker;

/// The process bounds this engine, so it has nothing to report, and a host must not
/// wait for a reading.
#[test]
fn a_worker_on_the_linked_engine_reports_no_usage() {
	let running = script_worker::run(
		&[
			("report.js", script_worker::REPORT),
			("worker.js", r#"import { report } from "./report.js"; report("ran");"#),
		],
		script_worker::limits(),
	);
	assert_eq!(running.next_report(), "ran");

	assert_eq!(running.into_usages(), []);
}

/// Linked into the process, QuickJS measures its own stack. A script that recurses
/// without end gets an error it can catch and its worker runs on, which a script in the
/// sandbox cannot rely on: there the same recursion ends the worker.
#[test]
fn a_script_that_recurses_without_end_can_catch_the_error_and_run_on() {
	let running = script_worker::run(
		&[(
			"worker.js",
			r"
			const recurse = () => recurse() + 1;
			try {
				recurse();
			} catch (error) {
				console.log(`caught ${error.name}`);
			}
			",
		)],
		script_worker::limits(),
	);

	assert_eq!(running.next_log(), (LogLevel::Info, "caught RangeError".to_string()));
}
