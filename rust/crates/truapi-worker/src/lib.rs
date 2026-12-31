//! Runs a product worker on a thread of its own.
//!
//! A worker is a folder of ES modules with one entry module. [`ScriptWorker::start`]
//! evaluates the entry and keeps the worker running. The script receives the frames its
//! owner [delivers](ScriptWorker::deliver). The owner receives what the script sends and
//! logs, and why it ended, through [`WorkerHost`]. The script runs in the environment
//! `truapi-worker-guest` provides, under the limits in [`WorkerLimits`].
//!
//! The crate does not depend on the TrUAPI core.

mod archive;
mod script_worker;
mod session;

pub use script_worker::{ScriptWorker, WorkerHost, WorkerLimits, WorkerScript, WorkerStop};
pub use truapi_worker_guest::{LogLevel, StartError};
