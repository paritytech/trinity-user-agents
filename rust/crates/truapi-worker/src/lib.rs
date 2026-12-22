//! Runs a product worker on a thread of its own.
//!
//! A worker is a folder of ES modules with one entry module. [`ScriptWorker::start`]
//! evaluates the entry and keeps the worker running. The script receives the frames its
//! owner [delivers](ScriptWorker::deliver). The owner receives what the script sends and
//! logs, the requests it makes with `fetch`, what it used of its engine's bounds, and why it
//! ended, through [`WorkerHost`]. The script
//! runs in the environment `truapi-worker-guest` provides, under the limits in [`WorkerLimits`].
//!
//! The sandboxed engine runs that environment and QuickJS as a wasm module translated to
//! C, with a bounds check on every memory access. A fault in the engine then ends the
//! worker with [`WorkerStop::Trapped`] and reaches nothing outside the worker's own
//! memory. A build for iOS or Android has only this engine. Other builds link QuickJS
//! into the process, and have the sandboxed engine too with the `sandbox` feature, as
//! `ScriptWorker::start_sandboxed`. The sandbox bounds memory and not time. The
//! turn budget is checked only when QuickJS asks. A script that exploits a bug in QuickJS
//! can stop it from asking, and then the worker's thread stays busy until the process
//! exits.
//!
//! The crate does not depend on the TrUAPI core.

mod archive;
mod cpu_time;
mod engine_usage;
#[cfg(linked_engine)]
mod linked;
#[cfg(sandbox_engine)]
mod sandbox;
mod script_worker;
mod session;

pub use engine_usage::EngineUsage;
pub use script_worker::{ScriptWorker, Trap, WorkerHost, WorkerLimits, WorkerScript, WorkerStop};
pub use session::RequestAnswer;
pub use truapi_worker_guest::{
	HttpFailure, HttpRequest, HttpResponse, LogLevel, StartError, TimeSettings,
};
