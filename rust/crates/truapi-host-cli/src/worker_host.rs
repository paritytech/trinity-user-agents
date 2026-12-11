//! Runs funding providers' workers when the core asks for them.
//!
//! The core's `Start` launches a provider's worker as a `bun` process on a
//! frame socket of its own, served as a Worker execution of the provider, the
//! same way `--execution-kind worker` serves a script. Its `Stop` kills it. A
//! worker that exits on its own is reported with `worker_exited`, and the core
//! starts it again while a session still holds it.
//!
//! A worker serves the runtime that started it, and holds it while it runs.
//! When `/session` or an import replaces that runtime, the host is shut down:
//! its workers are killed and it starts none again, so the old runtime is let
//! go, and the new one starts its own.
//!
//! Every start, stop and exit goes to the funding transcript, so a battery
//! can tell a worker the core started from one already running.

use std::{
	collections::HashMap,
	path::PathBuf,
	process::ExitStatus,
	sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use anyhow::Context as _;
use tokio::task::AbortHandle;
use truapi::{
	HostRuntime, SigningHost,
	host_logic::worker::{WorkerController, WorkerTransition},
	platform::{ExecutableKind, ProductId},
};

use crate::{
	frame_server, published_worker::PublishedWorkers, script_runner, terminal_ui::UiHandle,
	transcript::Transcript,
};

/// Where a provider's worker comes from.
#[derive(Clone)]
pub enum WorkerSource {
	/// A local script, from `TRUAPI_FUNDING_WORKERS`.
	Script(PathBuf),
	/// The bundle the provider publishes on dotNS, unpacked under `cache`.
	Published { workers: Arc<PublishedWorkers>, cache: PathBuf },
}

/// Starts and stops the workers of the providers it has a source for.
pub struct CliWorkerHost {
	sources: HashMap<ProductId, WorkerSource>,
	runtime: Weak<HostRuntime<SigningHost>>,
	/// Where worker output goes when the host runs a terminal UI.
	ui: Option<UiHandle>,
	transcript: Arc<Transcript>,
	tokio: tokio::runtime::Handle,
	running: Mutex<Running>,
	/// This host, for the launches it spawns.
	this: Weak<Self>,
}

/// The live launch of each provider's worker. A launch number tells the exit
/// of the live launch, which is reported, from one already stopped.
#[derive(Default)]
struct Running {
	next: u64,
	live: HashMap<ProductId, (u64, AbortHandle)>,
	/// Set once the host is shut down; it starts no worker after.
	shut_down: bool,
	/// Other tasks serving the runtime, stopped with the workers.
	held: Vec<AbortHandle>,
}

impl CliWorkerHost {
	/// Run the workers in `sources` on `runtime`'s demand, until the host
	/// answered is shut down. Must be called inside the Tokio runtime the
	/// workers run on.
	pub fn install(
		runtime: &Arc<HostRuntime<SigningHost>>,
		sources: HashMap<ProductId, WorkerSource>,
		ui: Option<UiHandle>,
		transcript: Arc<Transcript>,
	) -> anyhow::Result<Arc<Self>> {
		let host = Self::new(Arc::downgrade(runtime), sources, ui, transcript);
		anyhow::ensure!(
			runtime.worker_ledger().install_worker_controller(host.clone()),
			"the signing host already has a worker controller"
		);
		Ok(host)
	}

	fn new(
		runtime: Weak<HostRuntime<SigningHost>>,
		sources: HashMap<ProductId, WorkerSource>,
		ui: Option<UiHandle>,
		transcript: Arc<Transcript>,
	) -> Arc<Self> {
		Arc::new_cyclic(|this| Self {
			sources,
			runtime,
			ui,
			transcript,
			tokio: tokio::runtime::Handle::current(),
			running: Mutex::default(),
			this: this.clone(),
		})
	}

	/// Stop `task`, which holds the runtime the workers serve, when the host
	/// is shut down: at once when it already is.
	pub fn hold(&self, task: AbortHandle) {
		let mut running = self.running();
		if running.shut_down {
			task.abort();
		} else {
			running.held.push(task);
		}
	}

	/// Kill every live worker and start none again, as the runtime they
	/// serve is being replaced. Each one's runtime handle goes with it, and
	/// so does every held task's.
	pub fn shut_down(&self) {
		let live = {
			let mut running = self.running();
			running.shut_down = true;
			for task in running.held.drain(..) {
				task.abort();
			}
			std::mem::take(&mut running.live)
		};
		for (product_id, (_, task)) in live {
			task.abort();
			self.record(
				&product_id,
				serde_json::json!({ "transition": "Stop", "shut_down": true }),
			);
		}
	}

	fn running(&self) -> MutexGuard<'_, Running> {
		self.running.lock().unwrap_or_else(PoisonError::into_inner)
	}

	fn start(&self, product_id: &ProductId) {
		let Some(host) = self.this.upgrade() else {
			return;
		};
		let Some(source) = self.sources.get(product_id).cloned() else {
			tracing::warn!(%product_id, "the core asked for a worker this host has no source for");
			return;
		};
		// Held while the task is spawned, so its exit cannot be handled before
		// it is recorded as live.
		let mut running = self.running();
		if running.shut_down || running.live.contains_key(product_id) {
			return;
		}
		let launch = running.next;
		running.next += 1;
		self.record(product_id, serde_json::json!({ "transition": "Start" }));
		let task = self.tokio.spawn(host.serve(product_id.clone(), launch, source));
		running.live.insert(product_id.clone(), (launch, task.abort_handle()));
	}

	fn stop(&self, product_id: &ProductId) {
		let Some((_, task)) = self.running().live.remove(product_id) else {
			return;
		};
		// Dropping the worker's future kills its process.
		task.abort();
		self.record(product_id, serde_json::json!({ "transition": "Stop" }));
	}

	fn record(&self, product_id: &ProductId, mut line: serde_json::Value) {
		line["kind"] = "worker".into();
		line["provider"] = product_id.as_str().into();
		self.transcript.record(line);
	}

	/// Run launch `launch` of the worker until it exits, then tell the core
	/// when it was still the live launch. A `Stop` aborts this first.
	async fn serve(self: Arc<Self>, product_id: ProductId, launch: u64, source: WorkerSource) {
		let exited = match self.run(&product_id, source).await {
			Ok(status) => serde_json::json!(status.code()),
			Err(error) => {
				tracing::warn!(%product_id, error = %format!("{error:#}"), "the worker could not run");
				serde_json::json!(format!("{error:#}"))
			},
		};
		self.record(&product_id, serde_json::json!({ "exited": exited }));
		let live = {
			let mut running = self.running();
			let live = running.live.get(&product_id).is_some_and(|(live, _)| *live == launch);
			if live {
				running.live.remove(&product_id);
			}
			live
		};
		if live && let Some(runtime) = self.runtime.upgrade() {
			runtime.worker_exited(&product_id);
		}
	}

	/// Serve `product_id` as a Worker on a frame socket of its own and run
	/// its worker against it. Dropping the future kills the worker and lets
	/// go of the runtime.
	async fn run(
		&self,
		product_id: &ProductId,
		source: WorkerSource,
	) -> anyhow::Result<ExitStatus> {
		let runtime = self.runtime.upgrade().context("the signing host is gone")?;
		let (script, bundle) = match source {
			WorkerSource::Script(script) => (script, None),
			WorkerSource::Published { workers, cache } => {
				let unpacked = workers.unpack(product_id, &cache).await?;
				self.record(
					product_id,
					serde_json::json!({ "published": unpacked.script.display().to_string() }),
				);
				(unpacked.script, Some(unpacked.archive))
			},
		};
		let product = frame_server::ProductSelection::new(
			product_id.clone(),
			ExecutableKind::Worker,
			runtime.stack(),
		)?;
		let frames = frame_server::bind(None).await?;
		let frame_url = frames.endpoint().to_string();
		let ui = self.ui.clone();
		tokio::select! {
			status = script_runner::run_worker(&frame_url, product_id, &script, bundle.as_deref(), ui) => status,
			served = frame_server::accept_loop(runtime, product, frames) => {
				Err(served.err().unwrap_or_else(|| anyhow::anyhow!("the worker's frame server stopped")))
			},
		}
	}
}

impl WorkerController for CliWorkerHost {
	fn request_worker_transition(&self, product_id: &ProductId, transition: WorkerTransition) {
		match transition {
			WorkerTransition::Start => self.start(product_id),
			WorkerTransition::Stop => self.stop(product_id),
		}
	}
}

#[cfg(test)]
mod tests;
