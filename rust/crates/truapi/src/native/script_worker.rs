//! Runs a product's worker as a script inside the core.
//!
//! A host's worker engine opens the attempt's execution as it does for a web view, then
//! calls [`run_worker_script`] with the folder that holds the worker's modules. The core
//! runs the entry module in [`truapi_worker`] and carries frames between the script and
//! that execution's product connection. A request the script makes with `fetch` goes
//! out through the host's [`WorkerHttpClient`], to the addresses the product may reach.

mod frame_log;
mod requests;
mod usage_log;

use core::time::Duration;
use std::{
	io,
	path::PathBuf,
	sync::{
		Arc, Mutex, MutexGuard,
		atomic::{AtomicUsize, Ordering},
	},
};

use truapi_worker::{
	EngineUsage, HttpFailure, HttpRequest, LogLevel, RequestAnswer, ScriptWorker, TimeSettings, WorkerHost,
	WorkerLimits, WorkerScript, WorkerStop,
};

use self::{frame_log::Direction, usage_log::UsageLog};
pub use self::requests::{
	WorkerHttpClient, WorkerHttpError, WorkerHttpHeader, WorkerHttpRequest, WorkerHttpResponse,
};
use super::NativeProductExecution;
use crate::{
	FrameSink, ProductId, ProductRuntime, WorkerAttempt, WorkerLaunch, latest, logging::HostText,
	markers,
};

const DEFAULT_LIMITS: WorkerLimits = WorkerLimits {
	heap_bytes: 128 << 20,
	turn_budget: Duration::from_secs(10),
	queued_frames: 1024,
};

/// Most bytes the body of a script's request or of its response may have. The sandbox
/// copies a body through its memory beside the script's heap, which has this much room
/// for buffers in transit.
const MAX_REQUEST_BODY_BYTES: usize = 8 << 20;

/// Most frames of one worker the core may be handling at once. They are kept outside
/// the script's heap limit, so a script that sends faster than this ends its worker.
const MAX_FRAMES_IN_HANDLING: usize = 1024;

/// Why a worker's script was not started.
#[must_use]
#[derive(derive_more::Display)]
enum LaunchError {
	#[display("the execution closed while starting")]
	Closed,
	#[display("the worker's thread cannot be created: {_0}")]
	Thread(io::Error),
}

/// How the user's device shows time when a worker starts.
#[derive(uniffi::Record)]
pub struct WorkerTimeSettings {
	/// The device's time zone as an IANA name, such as `Europe/Berlin`.
	pub time_zone: String,
	/// Whether the device counts the hours of a day as twice twelve.
	pub hour12: bool,
}

/// Run the worker that `execution` serves as a script, and return the handle that stops it.
///
/// `execution` is the one a worker engine opened on the attempt it was asked to start.
/// `folder` holds the worker's modules, and the script reads nothing outside it. `entry`
/// is the entry module, a path relative to the folder. `time` is how the device shows
/// time, which the script reads through `Intl.DateTimeFormat`. `http_client` makes the requests
/// the script asks for with `fetch`, each only after the core found that the product
/// may reach its address.
///
/// Returns at once. The core reports the module start itself, and fails the attempt when
/// the script cannot start or ends without being stopped. A worker engine returns the
/// handle from its `start`. An execution of an App or a Widget runs nothing.
#[uniffi::export]
pub fn run_worker_script(
	execution: Arc<NativeProductExecution>,
	folder: String,
	entry: String,
	time: WorkerTimeSettings,
	http_client: Arc<dyn WorkerHttpClient>,
) -> Arc<dyn WorkerLaunch> {
	let time = TimeSettings { time_zone: time.time_zone, hour12: time.hour12 };
	let script = WorkerScript { root: PathBuf::from(folder), entry, time };
	run_script(execution, script, DEFAULT_LIMITS, http_client)
}

fn run_script(
	execution: Arc<NativeProductExecution>,
	script: WorkerScript,
	limits: WorkerLimits,
	http_client: Arc<dyn WorkerHttpClient>,
) -> Arc<dyn WorkerLaunch> {
	let Some(attempt) = execution.worker_attempt().cloned() else {
		tracing::error!("an execution that serves no worker was asked to run a script");
		return Arc::new(ScriptLaunch { running: None });
	};
	let launched = launch(&attempt, execution, script, limits, http_client);
	Arc::new(launched.unwrap_or_else(|reason| {
		attempt.failed(&reason.to_string());
		ScriptLaunch { running: None }
	}))
}

fn launch(
	attempt: &WorkerAttempt,
	execution: Arc<NativeProductExecution>,
	script: WorkerScript,
	limits: WorkerLimits,
	http_client: Arc<dyn WorkerHttpClient>,
) -> Result<ScriptLaunch, LaunchError> {
	let inbound = Arc::new(Inbound::new(attempt.product().clone()));
	let core = Arc::new(execution.connect(inbound.clone()).ok_or(LaunchError::Closed)?);
	let host = ScriptHost {
		attempt: attempt.clone(),
		core: core.clone(),
		inbound: inbound.clone(),
		handling: Handling::default(),
		execution: execution.clone(),
		http_client,
		usage_log: Mutex::default(),
	};
	#[cfg(feature = "worker-sandbox")]
	let started = ScriptWorker::start_sandboxed(script, limits, host);
	#[cfg(not(feature = "worker-sandbox"))]
	let started = ScriptWorker::start(script, limits, host);
	match started {
		Ok(worker) => inbound.attach(worker),
		Err(error) => {
			core.dispose();
			return Err(LaunchError::Thread(error));
		},
	}
	Ok(ScriptLaunch { running: Some(Running { inbound, core }) })
}

struct Running {
	inbound: Arc<Inbound>,
	core: Arc<ProductRuntime>,
}

struct ScriptLaunch {
	running: Option<Running>,
}

impl WorkerLaunch for ScriptLaunch {
	fn stop(&self) {
		if let Some(running) = &self.running {
			running.inbound.close();
			running.core.dispose();
		}
	}
}

/// An engine that discards the handle must not leave the script's thread running.
impl Drop for ScriptLaunch {
	fn drop(&mut self) {
		self.stop();
	}
}

/// Where the frames the core sends a worker go.
enum Delivery {
	/// The script's thread does not exist yet. These frames wait for it.
	Held(Vec<Vec<u8>>),
	Worker(ScriptWorker),
	Closed,
}

impl Default for Delivery {
	fn default() -> Self {
		Self::Held(Vec::new())
	}
}

/// The core's side of a worker's frame channel.
///
/// The product connection needs this sink before the worker exists, because the worker
/// needs the connection. Frames sent in between are held for it.
struct Inbound {
	product: ProductId,
	delivery: Mutex<Delivery>,
}

impl Inbound {
	fn new(product: ProductId) -> Self {
		Self { product, delivery: Mutex::default() }
	}

	fn delivery(&self) -> MutexGuard<'_, Delivery> {
		self.delivery.lock().expect("worker frame channel mutex poisoned")
	}

	fn attach(&self, worker: ScriptWorker) {
		let mut delivery = self.delivery();
		match core::mem::take(&mut *delivery) {
			Delivery::Closed | Delivery::Worker(_) => *delivery = Delivery::Closed,
			Delivery::Held(frames) => {
				for frame in frames {
					worker.deliver(frame);
				}
				*delivery = Delivery::Worker(worker);
			},
		}
	}

	/// Stop the worker and drop every later frame.
	fn close(&self) {
		*self.delivery() = Delivery::Closed;
	}
}

impl FrameSink for Inbound {
	fn emit_frame(&self, frame: Vec<u8>) {
		let mut delivery = self.delivery();
		if !matches!(*delivery, Delivery::Closed) {
			frame_log::log(Direction::ToScript, &self.product, &frame);
		}
		match &mut *delivery {
			Delivery::Held(frames) => frames.push(frame),
			Delivery::Worker(worker) => worker.deliver(frame),
			Delivery::Closed => {},
		}
	}
}

/// Counts the frames of one worker that the core is handling.
#[derive(Default)]
struct Handling(Arc<AtomicUsize>);

/// One frame's place in the count, given back when dropped.
struct Handled(Arc<AtomicUsize>);

impl Handling {
	/// Count one more frame, unless [`MAX_FRAMES_IN_HANDLING`] are counted already.
	fn begin(&self) -> Option<Handled> {
		if self.0.fetch_add(1, Ordering::Relaxed) < MAX_FRAMES_IN_HANDLING {
			Some(Handled(self.0.clone()))
		} else {
			self.0.fetch_sub(1, Ordering::Relaxed);
			None
		}
	}
}

impl Drop for Handled {
	fn drop(&mut self) {
		self.0.fetch_sub(1, Ordering::Relaxed);
	}
}

/// What a running script reaches in the core, called on the script's thread.
struct ScriptHost {
	attempt: WorkerAttempt,
	/// The core's end of the worker's connection, which takes the frames the script sends.
	core: Arc<ProductRuntime>,
	inbound: Arc<Inbound>,
	handling: Handling,
	/// Runs the core's handling of each frame the script sends.
	execution: Arc<NativeProductExecution>,
	http_client: Arc<dyn WorkerHttpClient>,
	usage_log: Mutex<UsageLog>,
}

impl ScriptHost {
	fn product_id(&self) -> &ProductId {
		self.attempt.product()
	}

	fn usage_log(&self) -> MutexGuard<'_, UsageLog> {
		self.usage_log.lock().expect("worker usage log mutex poisoned")
	}

	fn log_usage(&self, usage: EngineUsage) {
		tracing::info!(
			target: markers::WORKER_SCRIPT_LOG.target,
			product = %self.product_id(),
			"{usage}"
		);
	}
}

impl WorkerHost for ScriptHost {
	fn started(&self) {
		self.core.worker_connected();
		self.attempt.module_started();
	}

	fn send_frame(&self, frame: Vec<u8>) {
		let Some(handled) = self.handling.begin() else {
			self.attempt.failed("the script sent frames faster than the core handled them");
			self.inbound.close();
			return;
		};
		frame_log::log(Direction::ToCore, self.product_id(), &frame);
		let core = self.core.clone();
		self.execution.spawn(async move {
			if let Err(error) = core.receive_frame(frame).await {
				tracing::debug!(%error, "a worker's frame was refused");
			}
			drop(handled);
		});
	}

	fn log(&self, level: LogLevel, message: &str) {
		let product = self.product_id();
		let line = HostText::new(message);
		match level {
			LogLevel::Debug => {
				tracing::debug!(target: markers::WORKER_SCRIPT_LOG.target, %product, "{line}");
			},
			LogLevel::Info => {
				tracing::info!(target: markers::WORKER_SCRIPT_LOG.target, %product, "{line}");
			},
			LogLevel::Warn => {
				tracing::warn!(target: markers::WORKER_SCRIPT_LOG.target, %product, "{line}");
			},
			LogLevel::Error => {
				tracing::error!(target: markers::WORKER_SCRIPT_LOG.target, %product, "{line}");
			},
		}
	}

	fn start_request(&self, request: HttpRequest, answer: RequestAnswer) {
		let execution = self.execution.clone();
		let http_client = self.http_client.clone();
		self.execution.spawn(async move {
			let allowed = |host| may_reach(&execution, host);
			let outcome =
				requests::fetch(allowed, &*http_client, request, MAX_REQUEST_BODY_BYTES).await;
			answer.complete(outcome.map_err(|error| HttpFailure(error.to_string())));
		});
	}

	fn used(&self, usage: EngineUsage) {
		let grown = self.usage_log().grown(usage);
		if let Some(usage) = grown {
			self.log_usage(usage);
		}
	}

	fn stopped(&self, reason: WorkerStop) {
		let unlogged = self.usage_log().unlogged();
		if let Some(usage) = unlogged {
			self.log_usage(usage);
		}
		if reason == WorkerStop::Stopped {
			return;
		}
		let reason = reason.to_string();
		tracing::warn!(
			target: markers::WORKER_SCRIPT_ENDED.target,
			product = %self.product_id(),
			"{}",
			HostText::new(&reason)
		);
		self.attempt.failed(&reason);
	}
}

/// Whether the product `execution` serves may reach `host`, by the permission a request
/// from its web view is held to.
async fn may_reach(
	execution: &NativeProductExecution,
	host: String,
) -> Result<bool, requests::RequestError> {
	let permission = latest::RemotePermission::Remote { domains: vec![host] };
	let request = latest::RemotePermissionRequest { permission };
	let authorized = execution.authorize_remote_permission(request).await;
	authorized.map_err(|error| requests::RequestError::PermissionUnread(error.to_string()))
}

#[cfg(test)]
mod tests;
