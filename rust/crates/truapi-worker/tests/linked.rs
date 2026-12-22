//! The worker's suites with QuickJS linked into the process.

use std::io;

use truapi_worker::{ScriptWorker, WorkerHost, WorkerLimits, WorkerScript};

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
