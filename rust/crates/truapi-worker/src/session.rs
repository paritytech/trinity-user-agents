//! The worker thread: its event loop, timers and turn budget.

use core::{
	cell::{Cell, RefCell},
	convert::Infallible,
	sync::atomic::Ordering,
	time::Duration,
};
use std::{
	collections::BTreeMap,
	rc::Rc,
	sync::{Arc, mpsc},
	time::Instant,
};

use truapi_worker_abi::{
	GuestHost, GuestLimits, HttpFailure, HttpRequest, HttpResponse, LogLevel, TimeSettings,
};

use crate::{
	Trap, WorkerHost, WorkerLimits, WorkerScript, WorkerStop, archive::Archive,
	cpu_time::thread_cpu_time, engine_usage::EngineUsage, script_worker::Signals,
};

/// Deepest the JavaScript stack may grow before QuickJS throws a `RangeError`.
///
/// QuickJS ignores it in the sandbox, which ends a worker whose calls nest too deep with
/// [`Trap::StackExhausted`].
const SCRIPT_STACK_BYTES: usize = 1 << 20;

/// Most timers a script may have pending. The table lives outside the script's heap
/// limit, and no worker needs more. One more ends the worker.
const MAX_PENDING_TIMERS: usize = 10_000;

/// Most requests a script may have unanswered, counting those it stopped waiting for.
/// Their outcomes are held outside the script's heap limit until it takes them, so one
/// past this fails at once. The owner bounds the size of each.
const MAX_PENDING_REQUESTS: usize = 16;

/// Most bytes the host keeps of one text a script wrote.
///
/// A log line is cut here, and the host receives `…` after it.
pub const MAX_TEXT_BYTES: usize = 64 << 10;

/// What the worker's owner asks of its thread.
pub enum Command {
	/// Deliver one frame to the script.
	Frame(Vec<u8>),
	/// Give the script the outcome of the request it knows by this id.
	RequestOutcome(u32, Result<HttpResponse, HttpFailure>),
	/// End the worker.
	Stop,
}

/// A guest that did not start.
pub struct FailedStart {
	pub reason: WorkerStop,
	/// What it used until then, if the engine got as far as measuring it.
	pub usage: Option<EngineUsage>,
}

/// A started guest: QuickJS and the worker's environment on one engine.
pub trait GuestEngine<G: GuestHost>: Sized {
	/// Native stack the worker's thread needs for this engine.
	const THREAD_STACK_BYTES: usize;

	/// Run the entry module and the promise jobs it queued.
	fn start(
		host: Rc<G>,
		limits: &GuestLimits,
		time: &TimeSettings,
		entry: &str,
	) -> Result<Self, FailedStart>;

	/// Hand the script one frame and run the promise jobs that follow. After a trap the
	/// guest must not be called again.
	fn deliver_frame(&self, frame: Vec<u8>) -> Result<(), Trap>;

	/// Run the callback of timer `id` and the promise jobs that follow. After a trap the
	/// guest must not be called again.
	fn fire_timer(&self, id: u32) -> Result<(), Trap>;

	/// Give the script the outcome of request `id` and run the promise jobs that follow.
	/// After a trap the guest must not be called again.
	fn complete_request(
		&self,
		id: u32,
		outcome: Result<HttpResponse, HttpFailure>,
	) -> Result<(), Trap>;

	/// What the guest has used of this engine's bounds, if the engine measures it. Safe
	/// to ask after a trap.
	fn usage(&self) -> Option<EngineUsage>;
}

/// Where the outcome of one request goes. Dropping it fails the request.
pub struct RequestAnswer {
	id: u32,
	/// `None` once the outcome is sent.
	worker: Option<(mpsc::SyncSender<Command>, Arc<Signals>)>,
}

impl RequestAnswer {
	/// Give the script the outcome, without waiting for it.
	///
	/// A worker that has ended drops the outcome. An outcome that finds
	/// [`WorkerLimits::queued_frames`] already waiting ends the worker with
	/// [`WorkerStop::QueueFull`].
	pub fn complete(mut self, outcome: Result<HttpResponse, HttpFailure>) {
		self.send(outcome);
	}

	fn send(&mut self, outcome: Result<HttpResponse, HttpFailure>) {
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
		self.send(Err(HttpFailure("the request was abandoned".to_string())));
	}
}

/// Run `script` on the engine `E` until it ends, then tell `host` why.
pub fn run<E: GuestEngine<Session<H>>, H: WorkerHost>(
	script: &WorkerScript,
	limits: &WorkerLimits,
	host: H,
	commands: &mpsc::Receiver<Command>,
	answers: mpsc::SyncSender<Command>,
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
		pending_requests: Cell::new(0),
		answers,
		budget: limits.turn_budget,
		cpu_deadline: Cell::new(None),
		over_budget: Cell::new(false),
		entry_failure: RefCell::new(None),
		too_many_timers: Cell::new(false),
		signals,
	});
	let Err(reason) = session.clone().serve::<E>(script, limits.heap_bytes, commands);
	session.host.stopped(reason);
}

/// One worker's state, and the [`GuestHost`] its guest calls.
pub struct Session<H> {
	host: H,
	archive: Archive,
	started: Instant,
	timers: RefCell<BTreeMap<u32, Instant>>,
	/// How many requests have no outcome yet.
	pending_requests: Cell<usize>,
	/// The queue this worker's thread reads, where a request's outcome arrives.
	answers: mpsc::SyncSender<Command>,
	budget: Duration,
	/// The thread's CPU time at which the current turn is over its budget.
	cpu_deadline: Cell<Option<Duration>>,
	over_budget: Cell<bool>,
	entry_failure: RefCell<Option<String>>,
	too_many_timers: Cell<bool>,
	signals: Arc<Signals>,
}

impl<H: WorkerHost> Session<H> {
	fn serve<E: GuestEngine<Self>>(
		self: Rc<Self>,
		script: &WorkerScript,
		heap_bytes: usize,
		commands: &mpsc::Receiver<Command>,
	) -> Result<Infallible, WorkerStop> {
		let limits = GuestLimits { heap_bytes, stack_bytes: SCRIPT_STACK_BYTES };
		self.begin_turn();
		let started = E::start(self.clone(), &limits, &script.time, &script.entry);
		let ended = self.end_turn();
		let mut reported = None;
		let guest = match started {
			Ok(guest) => guest,
			Err(failed) => {
				self.report_usage(failed.usage, &mut reported);
				ended?;
				return Err(failed.reason);
			},
		};
		let served = ended.and_then(|()| {
			self.host.started();
			self.serve_commands(&guest, commands, &mut reported)
		});
		self.report_usage(guest.usage(), &mut reported);
		served
	}

	/// Hand the host `usage` if it is more than the host last had in `reported`.
	fn report_usage(&self, usage: Option<EngineUsage>, reported: &mut Option<EngineUsage>) {
		if let Some(grown) = usage.filter(|usage| *reported != Some(*usage)) {
			self.host.used(grown);
			*reported = usage;
		}
	}

	/// Serve timers, frames and request outcomes until the worker must end.
	fn serve_commands<E: GuestEngine<Self>>(
		&self,
		guest: &E,
		commands: &mpsc::Receiver<Command>,
		reported_usage: &mut Option<EngineUsage>,
	) -> Result<Infallible, WorkerStop> {
		loop {
			self.fire_due_timers(guest)?;
			self.report_usage(guest.usage(), reported_usage);
			// The session holds a sender for request outcomes, so the queue never
			// disconnects, and an owner that goes away stops the worker through `Signals`.
			let command = match self.next_timer() {
				Some(due) => {
					match commands.recv_timeout(due.saturating_duration_since(Instant::now())) {
						Ok(command) => Some(command),
						Err(mpsc::RecvTimeoutError::Timeout) => None,
						Err(mpsc::RecvTimeoutError::Disconnected) => {
							return Err(WorkerStop::Stopped);
						},
					}
				},
				None => Some(commands.recv().map_err(|mpsc::RecvError| WorkerStop::Stopped)?),
			};
			match command {
				Some(Command::Stop) => return Err(WorkerStop::Stopped),
				Some(Command::Frame(frame)) => self.turn(|| guest.deliver_frame(frame))?,
				Some(Command::RequestOutcome(id, outcome)) => {
					self.pending_requests.set(self.pending_requests.get().saturating_sub(1));
					self.turn(|| guest.complete_request(id, outcome))?;
				},
				None => {},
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
		} else if self.too_many_timers.get() {
			Err(WorkerStop::TooManyTimers)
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
			self.too_many_timers.set(true);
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

	fn start_request(&self, id: u32, request: HttpRequest) {
		let worker = Some((self.answers.clone(), self.signals.clone()));
		let answer = RequestAnswer { id, worker };
		let pending = self.pending_requests.get();
		self.pending_requests.set(pending + 1);
		if pending >= MAX_PENDING_REQUESTS {
			let refusal = format!(
				"{MAX_PENDING_REQUESTS} requests are unanswered, the most a worker may have"
			);
			return answer.complete(Err(HttpFailure(refusal)));
		}
		self.host.start_request(request, answer);
	}

	fn entry_failed(&self, error: &str) {
		self.entry_failure.replace(Some(error.to_string()));
	}

	fn should_interrupt(&self) -> bool {
		if self.signals.stopping.load(Ordering::Relaxed) ||
			self.signals.queue_full.load(Ordering::Relaxed) ||
			self.too_many_timers.get()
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
/// other than tab and line feed are replaced and a line past [`MAX_TEXT_BYTES`] is cut.
fn printable_line(message: &str) -> String {
	let mut line = String::with_capacity(message.len().min(MAX_TEXT_BYTES));
	for character in message.chars() {
		if line.len() + character.len_utf8() > MAX_TEXT_BYTES {
			line.push('…');
			break;
		}
		let keeps = !character.is_control() || matches!(character, '\t' | '\n');
		line.push(if keeps { character } else { char::REPLACEMENT_CHARACTER });
	}
	line
}
