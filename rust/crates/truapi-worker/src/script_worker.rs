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

use truapi_worker_guest::{LogLevel, StartError};

use crate::session::{self, Command};

/// Native stack of the worker's thread. QuickJS recurses on it, so it is larger than the
/// JavaScript stack limit.
const THREAD_STACK_BYTES: usize = 4 << 20;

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
	/// How long one turn may run. A turn is evaluating the entry, or handling one frame
	/// or one timer, each with the promise jobs it queues. A turn that runs past the
	/// budget stops the worker. A budget too long for the clock to represent never runs
	/// out.
	pub turn_budget: Duration,
	/// Most frames that may wait for the script at once. One more ends the worker,
	/// because the queue is kept outside the script's heap limit.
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
	/// The entry module threw after awaiting at its top level, once the worker had
	/// started. Carries the script's error.
	#[display("the entry module failed after the worker started: {_0}")]
	EntryFailed(String),
	/// One turn ran past [`WorkerLimits::turn_budget`].
	#[display("a turn of the script ran past its time budget")]
	BudgetExceeded,
	/// More than [`WorkerLimits::queued_frames`] frames waited for the script.
	#[display("the script fell too far behind the frames delivered to it")]
	QueueFull,
	/// The script set a timer while it had as many pending as a worker may have.
	#[display("the script had more timers pending than a worker may have")]
	TooManyTimers,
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

	/// The worker ended. The worker calls this once and calls nothing after it.
	fn stopped(&self, reason: WorkerStop);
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
		let (commands, received) = mpsc::sync_channel(limits.queued_frames);
		let signals = Arc::new(Signals::default());
		let thread_signals = signals.clone();
		thread::Builder::new()
			.name("truapi-worker".to_string())
			.stack_size(THREAD_STACK_BYTES)
			.spawn(move || session::run(&script, &limits, host, &received, thread_signals))?;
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
