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
pub struct WorkerLimits {
	/// Largest size of the script's heap. Past it an allocation throws an out-of-memory
	/// error the script can catch.
	pub heap_bytes: usize,
	/// How long one turn may run. A turn is evaluating the entry, or handling one frame
	/// or one timer, each with the promise jobs it queues. A turn that runs past the
	/// budget stops the worker. A budget too long for the clock to represent never runs
	/// out.
	pub turn_budget: Duration,
}

/// Why a worker ended.
#[derive(Debug, PartialEq, Eq)]
pub enum WorkerStop {
	/// Its owner stopped it.
	Stopped,
	/// The worker's folder could not be opened.
	FolderUnavailable(io::ErrorKind),
	/// The script did not start.
	StartFailed(StartError),
	/// One turn ran past [`WorkerLimits::turn_budget`].
	BudgetExceeded,
	/// The script set a timer while it had as many pending as a worker may have.
	TooManyTimers,
}

/// Where a running worker's output goes. The worker calls it on its own thread.
pub trait WorkerHost: Send + 'static {
	/// Take one frame the worker sent to the core.
	fn send_frame(&self, frame: Vec<u8>);

	/// Take one line the worker logged, or one the worker's runner logged about it.
	fn log(&self, level: LogLevel, message: &str);

	/// The worker ended. The worker calls this once and calls nothing after it.
	fn stopped(&self, reason: WorkerStop);
}

/// A running worker. Dropping it stops the worker.
pub struct ScriptWorker {
	commands: mpsc::Sender<Command>,
	stopping: Arc<AtomicBool>,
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
		let (commands, received) = mpsc::channel();
		let stopping = Arc::new(AtomicBool::new(false));
		let thread_stopping = stopping.clone();
		thread::Builder::new()
			.name("truapi-worker".to_string())
			.stack_size(THREAD_STACK_BYTES)
			.spawn(move || session::run(&script, &limits, host, &received, thread_stopping))?;
		Ok(Self { commands, stopping })
	}

	/// Hand one frame from the core to the script. A worker that has ended drops it.
	pub fn deliver(&self, frame: Vec<u8>) {
		let _ = self.commands.send(Command::Frame(frame));
	}

	/// Tell the worker to stop, without waiting for it.
	///
	/// The worker ends a script that is running, then reports [`WorkerStop::Stopped`]
	/// from its own thread.
	pub fn stop(&self) {
		self.stopping.store(true, Ordering::Relaxed);
		let _ = self.commands.send(Command::Stop);
	}
}

impl Drop for ScriptWorker {
	fn drop(&mut self) {
		self.stop();
	}
}
