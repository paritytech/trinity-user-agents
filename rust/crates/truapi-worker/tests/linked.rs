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
