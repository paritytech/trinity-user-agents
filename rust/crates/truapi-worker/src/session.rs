//! The worker thread: its event loop, timers and turn budget.

use core::{
	cell::{Cell, RefCell},
	sync::atomic::Ordering,
	time::Duration,
};
use std::{
	collections::BTreeMap,
	rc::Rc,
	sync::{Arc, mpsc},
	time::Instant,
};

use truapi_worker_guest::{Guest, GuestHost, GuestLimits, LogLevel};

use crate::{
	Trap, WorkerHost, WorkerLimits, WorkerScript, WorkerStop, archive::Archive,
	cpu_time::thread_cpu_time, script_worker::Signals,
};

/// Deepest the JavaScript stack may grow before QuickJS throws a `RangeError`.
const SCRIPT_STACK_BYTES: usize = 1 << 20;

/// Most timers a script may have pending. The table lives outside the script's heap
/// limit, and no worker needs more.
const MAX_PENDING_TIMERS: usize = 10_000;

/// Where a log line is cut. The host receives at most this many bytes of it, then `…`.
const MAX_LOG_LINE_BYTES: usize = 64 << 10;

/// What the worker's owner asks of its thread.
pub enum Command {
	/// Deliver one frame to the script.
	Frame(Vec<u8>),
	/// End the worker.
	Stop,
}

/// A started guest: QuickJS and the worker's environment on one engine.
pub trait GuestEngine<G: GuestHost>: Sized {
	/// Native stack the worker's thread needs for this engine.
	const THREAD_STACK_BYTES: usize;

	/// Run the entry module and the promise jobs it queued.
	fn start(host: Rc<G>, limits: &GuestLimits, entry: &str) -> Result<Self, WorkerStop>;

	/// Hand the script one frame and run the promise jobs that follow. After a trap the
	/// guest must not be called again.
	fn deliver_frame(&self, frame: Vec<u8>) -> Result<(), Trap>;

	/// Run the callback of timer `id` and the promise jobs that follow. After a trap the
	/// guest must not be called again.
	fn fire_timer(&self, id: u32) -> Result<(), Trap>;
}

/// QuickJS linked into this process. It never traps: a fault in it is a fault of the
/// process.
impl<G: GuestHost + 'static> GuestEngine<G> for Guest<G> {
	/// QuickJS recurses on the native stack, so it is larger than the JavaScript stack
	/// limit.
	const THREAD_STACK_BYTES: usize = 4 << 20;

	fn start(host: Rc<G>, limits: &GuestLimits, entry: &str) -> Result<Self, WorkerStop> {
		Guest::start(host, limits, entry).map_err(WorkerStop::StartFailed)
	}

	fn deliver_frame(&self, frame: Vec<u8>) -> Result<(), Trap> {
		Guest::deliver_frame(self, frame);
		Ok(())
	}

	fn fire_timer(&self, id: u32) -> Result<(), Trap> {
		Guest::fire_timer(self, id);
		Ok(())
	}
}

/// Run `script` on the engine `E` until it ends, then tell `host` why.
pub fn run<E: GuestEngine<Session<H>>, H: WorkerHost>(
	script: &WorkerScript,
	limits: &WorkerLimits,
	host: H,
	commands: &mpsc::Receiver<Command>,
	signals: Arc<Signals>,
) {
	let archive = match Archive::open(&script.root) {
		Ok(archive) => archive,
		Err(error) => return host.stopped(WorkerStop::FolderUnavailable(error.kind())),
	};
	// Shared with the callbacks QuickJS keeps for the life of the guest.
	let session = Rc::new(Session {
		host,
		archive,
		started: Instant::now(),
		timers: RefCell::new(BTreeMap::new()),
		budget: limits.turn_budget,
		cpu_deadline: Cell::new(None),
		over_budget: Cell::new(false),
		signals,
	});
	let reason = session.clone().serve::<E>(script, limits.heap_bytes, commands);
	session.host.stopped(reason);
}

/// One worker's state, and the [`GuestHost`] its guest calls.
pub struct Session<H> {
	host: H,
	archive: Archive,
	started: Instant,
	timers: RefCell<BTreeMap<u32, Instant>>,
	budget: Duration,
	/// The thread's CPU time at which the current turn is over its budget.
	cpu_deadline: Cell<Option<Duration>>,
	over_budget: Cell<bool>,
	signals: Arc<Signals>,
}

impl<H: WorkerHost> Session<H> {
	fn serve<E: GuestEngine<Self>>(
		self: Rc<Self>,
		script: &WorkerScript,
		heap_bytes: usize,
		commands: &mpsc::Receiver<Command>,
	) -> WorkerStop {
		let limits = GuestLimits { heap_bytes, stack_bytes: SCRIPT_STACK_BYTES };
		self.begin_turn();
		let started = E::start(self.clone(), &limits, &script.entry);
		if let Err(reason) = self.end_turn() {
			return reason;
		}
		let guest = match started {
			Ok(guest) => guest,
			Err(reason) => return reason,
		};
		self.host.started();

		loop {
			if let Err(reason) = self.fire_due_timers(&guest) {
				return reason;
			}
			let command = match self.next_timer() {
				Some(due) => {
					match commands.recv_timeout(due.saturating_duration_since(Instant::now())) {
						Ok(command) => Some(command),
						Err(mpsc::RecvTimeoutError::Timeout) => None,
						Err(mpsc::RecvTimeoutError::Disconnected) => return WorkerStop::Stopped,
					}
				},
				None => match commands.recv() {
					Ok(command) => Some(command),
					Err(mpsc::RecvError) => return WorkerStop::Stopped,
				},
			};
			let served = match command {
				Some(Command::Stop) => return WorkerStop::Stopped,
				Some(Command::Frame(frame)) => self.turn(|| guest.deliver_frame(frame)),
				None => Ok(()),
			};
			if let Err(reason) = served {
				return reason;
			}
		}
	}

	fn fire_due_timers<E: GuestEngine<Self>>(&self, guest: &E) -> Result<(), WorkerStop> {
		for id in self.take_due_timers(Instant::now()) {
			self.turn(|| guest.fire_timer(id))?;
		}
		Ok(())
	}

	fn turn(&self, work: impl FnOnce() -> Result<(), Trap>) -> Result<(), WorkerStop> {
		self.begin_turn();
		let outcome = work();
		self.end_turn()?;
		outcome.map_err(WorkerStop::Trapped)
	}

	fn begin_turn(&self) {
		self.over_budget.set(false);
		self.cpu_deadline.set(thread_cpu_time().checked_add(self.budget));
	}

	/// Why the worker must end after the turn that just ran, if it must.
	fn end_turn(&self) -> Result<(), WorkerStop> {
		if self.signals.stopping.load(Ordering::Relaxed) {
			Err(WorkerStop::Stopped)
		} else if self.signals.queue_full.load(Ordering::Relaxed) {
			Err(WorkerStop::QueueFull)
		} else if self.over_budget.get() {
			Err(WorkerStop::BudgetExceeded)
		} else {
			Ok(())
		}
	}

	fn next_timer(&self) -> Option<Instant> {
		self.timers.borrow().values().min().copied()
	}

	/// Remove and return the timers due by `now`, earliest first.
	fn take_due_timers(&self, now: Instant) -> Vec<u32> {
		let mut timers = self.timers.borrow_mut();
		let mut due: Vec<(Instant, u32)> =
			timers.iter().filter(|(_, at)| **at <= now).map(|(id, at)| (*at, *id)).collect();
		due.sort_unstable();
		for (_, id) in &due {
			timers.remove(id);
		}
		due.into_iter().map(|(_, id)| id).collect()
	}
}

impl<H: WorkerHost> GuestHost for Session<H> {
	fn send_frame(&self, frame: &[u8]) {
		self.host.send_frame(frame.to_vec());
	}

	fn load_module(&self, name: &str) -> Option<Vec<u8>> {
		match self.archive.read(name) {
			Ok(source) => Some(source),
			Err(error) => {
				self.log(LogLevel::Error, &format!("module {name} cannot be loaded: {error}"));
				None
			},
		}
	}

	fn set_timer(&self, id: u32, delay_ms: f64) {
		// A delay too long to represent never comes due.
		let due = Duration::try_from_secs_f64(delay_ms / 1000.0)
			.ok()
			.and_then(|delay| Instant::now().checked_add(delay));
		let mut timers = self.timers.borrow_mut();
		let Some(due) = due else {
			timers.remove(&id);
			return;
		};
		if timers.len() >= MAX_PENDING_TIMERS && !timers.contains_key(&id) {
			let refusal = format!(
				"a timer was not set: {MAX_PENDING_TIMERS} are pending, the most a worker may have"
			);
			self.log(LogLevel::Error, &refusal);
			return;
		}
		timers.insert(id, due);
	}

	fn clear_timer(&self, id: u32) {
		self.timers.borrow_mut().remove(&id);
	}

	fn now_ms(&self) -> f64 {
		self.started.elapsed().as_secs_f64() * 1000.0
	}

	fn fill_random(&self, bytes: &mut [u8]) {
		getrandom::getrandom(bytes).expect("the system provides random bytes");
	}

	fn log(&self, level: LogLevel, message: &str) {
		self.host.log(level, &printable_line(message));
	}

	fn should_interrupt(&self) -> bool {
		if self.signals.stopping.load(Ordering::Relaxed) ||
			self.signals.queue_full.load(Ordering::Relaxed)
		{
			return true;
		}
		let over = self.cpu_deadline.get().is_some_and(|deadline| thread_cpu_time() > deadline);
		if over {
			self.over_budget.set(true);
		}
		over
	}
}

/// `message` as the host may log it: the script chose its content, so control characters
/// other than tab and line feed are replaced and a line past [`MAX_LOG_LINE_BYTES`] is cut.
fn printable_line(message: &str) -> String {
	let mut line = String::with_capacity(message.len().min(MAX_LOG_LINE_BYTES));
	for character in message.chars() {
		if line.len() + character.len_utf8() > MAX_LOG_LINE_BYTES {
			line.push('…');
			break;
		}
		let keeps = !character.is_control() || matches!(character, '\t' | '\n');
		line.push(if keeps { character } else { char::REPLACEMENT_CHARACTER });
	}
	line
}
