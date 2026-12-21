//! The handle to a running worker and what its owner supplies.

use core::{
	sync::atomic::{AtomicBool, Ordering},
	time::Duration,
};
use std::{
	io,
	path::PathBuf,
	sync::{Arc, mpsc},
	thread,
};

use derive_more::Display;

use truapi_worker_guest::{HttpRequest, HttpResponse, LogLevel, StartError};

use crate::session::{self, Command, GuestEngine, Session};

/// What to run.
pub struct WorkerScript {
	/// The worker's folder. Modules load only from here.
	pub root: PathBuf,
	/// The entry module, a path relative to the folder.
	pub entry: String,
}

/// What the worker enforces on the script.
#[derive(Clone)]
pub struct WorkerLimits {
	/// Largest size of the script's heap. Past it an allocation throws an out-of-memory
	/// error the script can catch.
	pub heap_bytes: usize,
	/// How much CPU time one turn may use on the worker's thread. A turn is evaluating the
	/// entry, or handling one frame, one timer or the outcome of one request, each with
	/// the promise jobs it queues. A
	/// turn that uses more stops the worker. Time the thread is blocked or the app is
	/// suspended does not count. A budget too long for the clock to represent never runs
	/// out.
	pub turn_budget: Duration,
	/// Most frames and request outcomes that may wait for the script at once. One more
	/// ends the worker, because the queue is kept outside the script's heap limit.
	pub queued_frames: usize,
}

/// Why a worker ended.
#[derive(Debug, Display, PartialEq, Eq)]
pub enum WorkerStop {
	/// Its owner stopped it.
	#[display("the worker was stopped")]
	Stopped,
	/// The worker's folder could not be opened.
	#[display("the worker's folder cannot be opened: {_0}")]
	FolderUnavailable(io::ErrorKind),
	/// The script did not start.
	#[display("the script did not start: {_0}")]
	StartFailed(StartError),
	/// One turn used more CPU time than [`WorkerLimits::turn_budget`].
	#[display("a turn of the script ran past its time budget")]
	BudgetExceeded,
	/// More than [`WorkerLimits::queued_frames`] frames and request outcomes waited for
	/// the script.
	#[display("the script fell too far behind the frames delivered to it")]
	QueueFull,
	/// The engine faulted inside its sandbox.
	#[display("the engine faulted in its sandbox: {_0}")]
	Trapped(Trap),
}

/// How a sandboxed engine faulted.
#[derive(Debug, Display, PartialEq, Eq)]
pub enum Trap {
	/// It read or wrote outside its memory.
	#[display("an access outside its memory")]
	OutOfBounds,
	/// It reached code that must not run, which is how it aborts.
	#[display("it aborted")]
	Unreachable,
	/// Its calls nested deeper than its stack allows.
	#[display("its call stack was exhausted")]
	StackExhausted,
	/// Another trap, by the number the wasm2c runtime gives it.
	#[display("trap {_0}")]
	Other(u32),
}

/// What the owner's handle tells the worker's thread outside the command queue.
#[derive(Default)]
pub struct Signals {
	/// The owner asked the worker to stop.
	pub stopping: AtomicBool,
	/// A frame found the command queue full.
	pub queue_full: AtomicBool,
}

/// Where a running worker's output goes. The worker calls it on its own thread.
pub trait WorkerHost: Send + 'static {
	/// The entry module and the promise jobs it queued have run. The worker calls this
	/// once, before it hands the script any frame.
	fn started(&self);

	/// Take one frame the worker sent to the core.
	fn send_frame(&self, frame: Vec<u8>);

	/// Take one line the worker logged, or one the worker's runner logged about it.
	fn log(&self, level: LogLevel, message: &str);

	/// Make the request the script asked for with `fetch`, and give its outcome to
	/// `answer`. This must return without waiting for the outcome.
	fn start_request(&self, request: HttpRequest, answer: RequestAnswer);

	/// The worker ended. The worker calls this once and calls nothing after it.
	fn stopped(&self, reason: WorkerStop);
}

/// Where the outcome of one request goes. Dropping it fails the request.
pub struct RequestAnswer {
	id: u32,
	/// `None` once the outcome is sent.
	worker: Option<(mpsc::SyncSender<Command>, Arc<Signals>)>,
}

impl RequestAnswer {
	pub(crate) fn new(id: u32, commands: mpsc::SyncSender<Command>, signals: Arc<Signals>) -> Self {
		Self { id, worker: Some((commands, signals)) }
	}

	/// Give the script the outcome, without waiting for it. A failure rejects the
	/// script's `fetch` with `reason` in its message.
	///
	/// A worker that has ended drops the outcome, and so does a script that stopped
	/// waiting for it. An outcome that finds [`WorkerLimits::queued_frames`] already
	/// waiting ends the worker with [`WorkerStop::QueueFull`].
	pub fn complete(mut self, outcome: Result<HttpResponse, String>) {
		self.send(outcome);
	}

	fn send(&mut self, outcome: Result<HttpResponse, String>) {
		let Some((commands, signals)) = self.worker.take() else {
			return;
		};
		let outcome = Command::RequestOutcome(self.id, outcome);
		if let Err(mpsc::TrySendError::Full(_)) = commands.try_send(outcome) {
			signals.queue_full.store(true, Ordering::Relaxed);
		}
	}
}

impl Drop for RequestAnswer {
	fn drop(&mut self) {
		self.send(Err("the request was abandoned".to_string()));
	}
}

/// A running worker. Dropping it stops the worker.
pub struct ScriptWorker {
	commands: mpsc::SyncSender<Command>,
	signals: Arc<Signals>,
}

impl ScriptWorker {
	/// Start `script` on a thread of its own and return at once.
	///
	/// Fails only if the system cannot create the thread. The worker reports a script
	/// that does not start through [`WorkerHost::stopped`].
	pub fn start<H: WorkerHost>(
		script: WorkerScript,
		limits: WorkerLimits,
		host: H,
	) -> io::Result<Self> {
		#[cfg(linked_engine)]
		return Self::start_on::<truapi_worker_guest::Guest<Session<H>>, H>(script, limits, host);
		#[cfg(not(linked_engine))]
		Self::start_sandboxed(script, limits, host)
	}

	/// Start `script` as [`start`](Self::start) does, with the engine in its sandbox.
	#[cfg(sandbox_engine)]
	pub fn start_sandboxed<H: WorkerHost>(
		script: WorkerScript,
		limits: WorkerLimits,
		host: H,
	) -> io::Result<Self> {
		Self::start_on::<crate::sandbox::Sandbox, H>(script, limits, host)
	}

	fn start_on<E: GuestEngine<Session<H>>, H: WorkerHost>(
		script: WorkerScript,
		limits: WorkerLimits,
		host: H,
	) -> io::Result<Self> {
		let (commands, received) = mpsc::sync_channel(limits.queued_frames);
		let signals = Arc::new(Signals::default());
		let thread_signals = signals.clone();
		let answers = commands.clone();
		thread::Builder::new()
			.name("truapi-worker".to_string())
			.stack_size(E::THREAD_STACK_BYTES)
			.spawn(move || {
				session::run::<E, H>(&script, &limits, host, &received, answers, thread_signals)
			})?;
		Ok(Self { commands, signals })
	}

	/// Hand one frame from the core to the script, without waiting for it.
	///
	/// A worker that has ended drops the frame. A frame that finds
	/// [`WorkerLimits::queued_frames`] already waiting is dropped too, and the worker ends
	/// with [`WorkerStop::QueueFull`].
	pub fn deliver(&self, frame: Vec<u8>) {
		if let Err(mpsc::TrySendError::Full(_)) = self.commands.try_send(Command::Frame(frame)) {
			self.signals.queue_full.store(true, Ordering::Relaxed);
		}
	}

	/// Tell the worker to stop, without waiting for it.
	///
	/// The worker ends a script that is running, then reports [`WorkerStop::Stopped`]
	/// from its own thread.
	pub fn stop(&self) {
		self.signals.stopping.store(true, Ordering::Relaxed);
		// A full queue needs no wake-up, because the thread reads the flag after its turn.
		let _ = self.commands.try_send(Command::Stop);
	}
}

impl Drop for ScriptWorker {
	fn drop(&mut self) {
		self.stop();
	}
}
