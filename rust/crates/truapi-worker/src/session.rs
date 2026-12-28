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
	WorkerHost, WorkerLimits, WorkerScript, WorkerStop, archive::Archive, script_worker::Signals,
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

/// Run `script` until it ends, then tell `host` why.
pub fn run<H: WorkerHost>(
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
		deadline: Cell::new(None),
		over_budget: Cell::new(false),
		entry_failure: RefCell::new(None),
		signals,
	});
	let reason = session.clone().serve(script, limits.heap_bytes, commands);
	session.host.stopped(reason);
}

struct Session<H> {
	host: H,
	archive: Archive,
	started: Instant,
	timers: RefCell<BTreeMap<u32, Instant>>,
	budget: Duration,
	deadline: Cell<Option<Instant>>,
	over_budget: Cell<bool>,
	entry_failure: RefCell<Option<String>>,
	signals: Arc<Signals>,
}

impl<H: WorkerHost> Session<H> {
	fn serve(
		self: Rc<Self>,
		script: &WorkerScript,
		heap_bytes: usize,
		commands: &mpsc::Receiver<Command>,
	) -> WorkerStop {
		let limits = GuestLimits { heap_bytes, stack_bytes: SCRIPT_STACK_BYTES };
		self.begin_turn();
		let started = Guest::start(self.clone(), &limits, &script.entry);
		if let Err(reason) = self.end_turn() {
			return reason;
		}
		let guest = match started {
			Ok(guest) => guest,
			Err(error) => return WorkerStop::StartFailed(error),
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

	fn fire_due_timers(&self, guest: &Guest<Self>) -> Result<(), WorkerStop> {
		for id in self.take_due_timers(Instant::now()) {
			self.turn(|| guest.fire_timer(id))?;
		}
		Ok(())
	}

	fn turn(&self, work: impl FnOnce()) -> Result<(), WorkerStop> {
		self.begin_turn();
		work();
		self.end_turn()
	}

	fn begin_turn(&self) {
		self.over_budget.set(false);
		self.deadline.set(Instant::now().checked_add(self.budget));
	}

	/// Why the worker must end after the turn that just ran, if it must.
	fn end_turn(&self) -> Result<(), WorkerStop> {
		if self.signals.stopping.load(Ordering::Relaxed) {
			Err(WorkerStop::Stopped)
		} else if self.signals.queue_full.load(Ordering::Relaxed) {
			Err(WorkerStop::QueueFull)
		} else if self.over_budget.get() {
			Err(WorkerStop::BudgetExceeded)
		} else if let Some(error) = self.entry_failure.take() {
			Err(WorkerStop::EntryFailed(error))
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

	fn entry_failed(&self, error: &str) {
		self.entry_failure.replace(Some(error.to_string()));
	}

	fn should_interrupt(&self) -> bool {
		if self.signals.stopping.load(Ordering::Relaxed) ||
			self.signals.queue_full.load(Ordering::Relaxed)
		{
			return true;
		}
		let over = self.deadline.get().is_some_and(|deadline| Instant::now() > deadline);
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
