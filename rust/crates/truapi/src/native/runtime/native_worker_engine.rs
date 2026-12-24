//! Native worker launches managed by the core.

mod source;

use super::{HostRejection, NativeProductExecution, quickjs, shared_native_executor};
use crate::{WorkerAttempt, WorkerEngine, WorkerLaunch};
use std::sync::Arc;
use tokio::task::JoinHandle;

pub use source::WorkerSource;

/// The platform services the core needs for a product's worker.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait WorkerHost: Send + Sync {
	/// Resolve the product location and bind its platform callbacks to this attempt.
	///
	/// Fails when the product has no worker or its services cannot open. Cancellation
	/// during preparation must release any resources the host has not handed over.
	async fn prepare(
		&self,
		attempt: Arc<WorkerAttempt>,
	) -> Result<WorkerEnvironment, HostRejection>;
}

/// The inputs to one worker launch, bound to its issuing host.
#[derive(uniffi::Record)]
pub struct WorkerEnvironment {
	/// The execution opened on this attempt with the product's callbacks.
	pub execution: Arc<NativeProductExecution>,
	/// Where the core reads the entry module.
	pub source: WorkerSource,
}

/// Run a host's product workers in the native core.
///
/// The host supplies its product locations and services. The core owns startup,
/// readiness, interruption and retirement of every interpreter.
#[uniffi::export]
pub fn native_worker_engine(host: Arc<dyn WorkerHost>) -> Arc<dyn WorkerEngine> {
	Arc::new(Engine(host))
}

struct Engine(Arc<dyn WorkerHost>);

struct Launch(Option<JoinHandle<()>>);

impl WorkerLaunch for Launch {
	fn stop(&self) {
		if let Some(task) = &self.0 {
			task.abort();
		}
	}
}

impl WorkerEngine for Engine {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let executor = match shared_native_executor() {
			Ok(executor) => executor,
			Err(error) => {
				attempt.failed(&error.to_string());
				return Arc::new(Launch(None));
			},
		};
		let host = self.0.clone();
		let task = executor.handle().spawn(async move {
			if let Err(error) = run(host, &attempt).await {
				attempt.failed(&error.to_string());
			}
		});
		Arc::new(Launch(Some(task)))
	}
}

/// The platform callbacks stay alive until both the execution and interpreter are done.
pub struct Resources(Arc<dyn WorkerLaunch>);

#[uniffi::export]
impl NativeProductExecution {
	/// Bind the platform services before returning from an asynchronous worker preparation.
	///
	/// Retirement calls `resources.stop()` even if it races the return to Rust.
	/// A non-worker, duplicate or retired execution rejects and stops the given services.
	pub fn worker_environment(
		self: Arc<Self>,
		source: WorkerSource,
		resources: Arc<dyn WorkerLaunch>,
	) -> Result<WorkerEnvironment, HostRejection> {
		let services = Arc::new(Resources(resources));
		{
			let mut slot =
				self.transport.worker_resources.lock().expect("worker resources mutex poisoned");
			if self.worker.is_none() || self.transport.is_closed() || slot.is_some() {
				return Err(HostRejection::Rejected {
					reason: "worker execution unavailable".into(),
				});
			}
			*slot = Some(services);
		}
		Ok(WorkerEnvironment { execution: self, source })
	}
}

impl Drop for Resources {
	fn drop(&mut self) {
		self.0.stop();
	}
}

async fn run(host: Arc<dyn WorkerHost>, attempt: &Arc<WorkerAttempt>) -> Result<(), HostRejection> {
	let WorkerEnvironment { execution, source } = host.prepare(attempt.clone()).await?;
	if !attempt.belongs_to(execution.runtime.workers()) ||
		execution.worker.as_ref().is_none_or(|worker| worker.id() != attempt.id())
	{
		return Err(HostRejection::Rejected {
			reason: "worker execution belongs to another attempt".into(),
		});
	}
	let resources = execution
		.transport
		.worker_resources
		.lock()
		.expect("worker resources mutex poisoned")
		.clone()
		.ok_or_else(|| HostRejection::Rejected { reason: "worker services unavailable".into() })?;
	let module = source::load(source)
		.await
		.map_err(|error| HostRejection::Rejected { reason: error.to_string() })?;
	let _worker = quickjs::QuickJsWorker::start(
		&execution,
		attempt.clone(),
		module.entry,
		module.source,
		move || drop(resources),
	)?;
	core::future::pending().await
}
