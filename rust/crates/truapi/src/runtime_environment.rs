//! Host services and task execution for a core module without an OS runtime.

use core::future::Future;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use futures::{
	StreamExt,
	channel::mpsc::{self, UnboundedReceiver, UnboundedSender},
	future::BoxFuture,
	stream::FuturesUnordered,
};

/// A local diagnostic's console severity.
///
/// Console output stays on the device; host telemetry follows its own marker policy.
#[derive(uniffi::Enum)]
pub enum ConsoleLogLevel {
	/// A failed operation or invalid protocol message.
	Error,
	/// An unexpected condition the core can recover from.
	Warn,
	/// An operational detail requested by the host's log level.
	Info,
	/// Verbose diagnostics, including trace output.
	Debug,
}

/// A host environment could not be installed, started or called.
///
/// Environment installation and executor startup each happen once per core module.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum RuntimeEnvironmentError {
	/// The module's host services have not been installed.
	#[error("the runtime environment has not been installed")]
	NotInstalled,
	/// A host already owns the module's environment.
	#[error("the runtime environment is already installed")]
	AlreadyInstalled,
	/// The module's executor has already been started.
	#[error("the runtime executor has already been started")]
	ExecutorAlreadyStarted,
	/// A host service failed.
	#[error("{reason}")]
	Host {
		/// The failure reported by the host.
		reason: String,
	},
}

impl From<uniffi::UnexpectedUniFFICallbackError> for RuntimeEnvironmentError {
	fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
		Self::Host { reason: crate::logging::bound_host_text(&error.reason) }
	}
}

/// Host facilities shared by every runtime in one core module.
///
/// Install these before creating a runtime. Synchronous callbacks must return
/// promptly; asynchronous callbacks must release their work when cancelled.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait RuntimeEnvironment: Send + Sync {
	/// Current Unix time in milliseconds, from the host's wall clock.
	///
	/// Values before the Unix epoch saturate to zero.
	fn unix_time_millis(&self) -> u64;

	/// Write a local diagnostic without exporting it as host telemetry.
	///
	/// The core has already applied the requested verbosity threshold.
	fn console_log(&self, level: ConsoleLogLevel, message: String);

	/// Read the lazy ring-VRF module bundled with this core.
	///
	/// The core verifies these bytes before asking the host to start them.
	async fn read_vrf_module(&self) -> Result<Vec<u8>, RuntimeEnvironmentError>;

	/// Start the ring-VRF module from the bytes the core verified.
	///
	/// Resolve only when its operations are callable. A failure permits a later retry.
	async fn start_vrf_module(
		&self,
		verified_bytes: Vec<u8>,
	) -> Result<(), RuntimeEnvironmentError>;

	/// Return the module's SCALE-encoded ring-member answer.
	///
	/// Called only after module startup; `entropy` contains 32 bytes.
	fn vrf_member(&self, entropy: Vec<u8>) -> Result<Vec<u8>, RuntimeEnvironmentError>;

	/// Return the module's SCALE-encoded signature answer.
	///
	/// Called only after module startup; `entropy` contains 32 bytes.
	fn vrf_sign(
		&self,
		entropy: Vec<u8>,
		message: Vec<u8>,
	) -> Result<Vec<u8>, RuntimeEnvironmentError>;

	/// Return the module's SCALE-encoded context-alias answer.
	///
	/// Called only after module startup; `entropy` contains 32 bytes.
	fn vrf_alias(
		&self,
		entropy: Vec<u8>,
		context: Vec<u8>,
	) -> Result<Vec<u8>, RuntimeEnvironmentError>;

	/// Return the module's SCALE-encoded proof and alias answer.
	///
	/// `domain` is the ring size, and `members` concatenates 32-byte member keys.
	fn vrf_prove(
		&self,
		entropy: Vec<u8>,
		domain: u32,
		member: Vec<u8>,
		members: Vec<u8>,
		context: Vec<u8>,
		message: Vec<u8>,
	) -> Result<Vec<u8>, RuntimeEnvironmentError>;

	/// Return the module's SCALE-encoded proof and aliases for multiple contexts.
	///
	/// `domain` is the ring size; `members` and `contexts` concatenate 32-byte values.
	fn vrf_prove_multi_context(
		&self,
		entropy: Vec<u8>,
		domain: u32,
		member: Vec<u8>,
		members: Vec<u8>,
		contexts: Vec<u8>,
		message: Vec<u8>,
	) -> Result<Vec<u8>, RuntimeEnvironmentError>;
}

static ENVIRONMENT: OnceLock<Arc<dyn RuntimeEnvironment>> = OnceLock::new();

/// Install the host services for this core module.
///
/// Fails if another environment is installed. It remains alive independently
/// of individual host runtimes, so one runtime's teardown cannot replace it.
#[uniffi::export]
pub fn install_runtime_environment(
	environment: Arc<dyn RuntimeEnvironment>,
) -> Result<(), RuntimeEnvironmentError> {
	ENVIRONMENT
		.set(environment)
		.map_err(|_| RuntimeEnvironmentError::AlreadyInstalled)
}

/// The module's installed host services.
///
/// Fails when the host has not completed environment installation.
pub fn host() -> Result<&'static Arc<dyn RuntimeEnvironment>, RuntimeEnvironmentError> {
	ENVIRONMENT.get().ok_or(RuntimeEnvironmentError::NotInstalled)
}

struct TaskQueue {
	sender: UnboundedSender<BoxFuture<'static, ()>>,
	receiver: Mutex<Option<UnboundedReceiver<BoxFuture<'static, ()>>>>,
}

static TASKS: LazyLock<TaskQueue> = LazyLock::new(|| {
	let (sender, receiver) = mpsc::unbounded();
	TaskQueue { sender, receiver: Mutex::new(Some(receiver)) }
});

/// Queue background work on the module's executor.
///
/// A stopped executor cancels newly submitted work, as native runtime shutdown does.
pub fn spawn(task: impl Future<Output = ()> + Send + 'static) {
	let _ = TASKS.sender.unbounded_send(Box::pin(task));
}

/// Drive background tasks for this core module until the host cancels this call.
///
/// Start once after environment installation and before creating host runtimes.
/// Keep the call alive while any runtime is in use. Cancelling it drops pending
/// tasks and closes the executor permanently; destroying one runtime does not.
/// Fails if the environment is missing or the executor has already been started.
///
/// # Panics
/// Panics if an earlier panic poisoned the executor's startup lock.
#[uniffi::export]
pub async fn run_executor() -> Result<(), RuntimeEnvironmentError> {
	host()?;
	let mut receiver = TASKS
		.receiver
		.lock()
		.expect("executor startup lock is not poisoned")
		.take()
		.ok_or(RuntimeEnvironmentError::ExecutorAlreadyStarted)?;
	let mut tasks = FuturesUnordered::new();
	loop {
		if tasks.is_empty() {
			let Some(task) = receiver.next().await else {
				return Ok(());
			};
			tasks.push(task);
		} else {
			futures::select! {
				task = receiver.next() => {
					let Some(task) = task else {
						return Ok(());
					};
					tasks.push(task);
				},
				() = tasks.select_next_some() => {},
			}
		}
	}
}
