//! Reference-counted demand on product workers.
//!
//! A product has one worker. The host keeps one reference count per worker:
//! the first reference starts it, and when the count returns to zero the host
//! may stop it. The manager owns the counts; starting and stopping the
//! executable stays with the host.

mod worker_hold;

pub use worker_hold::WorkerHold;

use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
};

use core::time::Duration;

use crate::{Spawner, host_logic::worker::WorkerTransition, platform::ProductId, time::Backoff};

/// Host control of product workers, driven by reference-counted demand.
/// Requests arrive in the manager's order, whether the host or core took or dropped
/// the reference that crossed zero.
pub trait WorkerController: Send + Sync {
	/// Request that the host start the worker or allow it to stop.
	fn request_worker_transition(&self, product_id: &ProductId, transition: WorkerTransition);

	/// The product's worker crashed `crashes` times in a row while it was
	/// needed, so the host tells the user it is not working. The core keeps
	/// starting it again, waiting longer each time.
	fn worker_crashing(&self, _product_id: &ProductId, _crashes: u32) {}
}

/// An exit more than this long after the previous one starts a new run of
/// crashes, in milliseconds.
const CRASH_RUN_WINDOW_MS: u64 = 60_000;
/// The wait before restarting a worker after its second crash in a run; it
/// doubles with each further crash.
const RESTART_BACKOFF_FIRST: Duration = Duration::from_secs(1);
/// The longest wait before restarting a crashed worker.
const RESTART_BACKOFF_LONGEST: Duration = Duration::from_mins(5);
/// The crash in a run on which the host is told the worker is not working.
const CRASH_NOTICE_AFTER: u32 = 3;

/// What the ledger reports to the host, in the order it happened.
enum LedgerEvent {
	Transition(ProductId, WorkerTransition),
	Crashing(ProductId, u32),
}

/// A product's run of crashes.
struct CrashRun {
	/// Crashes in the run so far.
	crashes: u32,
	/// The waits before the run's next restarts.
	backoff: Backoff,
	/// When the last one was reported, in Unix milliseconds.
	last_exit_ms: u64,
	/// Whether a restart waits out its backoff.
	restart_pending: bool,
}

/// Counts and the transitions they have produced but not yet reported.
#[derive(Default)]
struct WorkerLedger {
	/// Reference counts keyed by product id. A product with no references has
	/// no entry.
	references: HashMap<ProductId, usize>,
	/// Each product's current run of crashes.
	crashes: HashMap<ProductId, CrashRun>,
	/// Events in ledger order, waiting for the draining thread.
	pending: VecDeque<LedgerEvent>,
	/// Whether a thread is already draining `pending`.
	draining: bool,
}

impl WorkerLedger {
	/// Queue asking the host to move `product_id`'s worker by `transition`.
	fn request(&mut self, product_id: &ProductId, transition: WorkerTransition) {
		self.pending.push_back(LedgerEvent::Transition(product_id.clone(), transition));
	}
}

/// One manager per host for the demand on its product workers and the
/// restarts of the ones that crash.
pub struct WorkerManager {
	ledger: Mutex<WorkerLedger>,
	controller: OnceLock<Arc<dyn WorkerController>>,
	spawner: Spawner,
	weak: Weak<Self>,
}

/// Create a manager whose restarts run on the host's executor.
pub fn new(spawner: Spawner) -> Arc<WorkerManager> {
	Arc::new_cyclic(|weak| WorkerManager {
		ledger: Mutex::default(),
		controller: OnceLock::new(),
		spawner,
		weak: weak.clone(),
	})
}

impl WorkerManager {
	fn ledger(&self) -> MutexGuard<'_, WorkerLedger> {
		self.ledger.lock().expect("worker ledger mutex poisoned")
	}

	/// Take one reference on the product's worker. The first one requests
	/// [`WorkerTransition::Start`] through the installed controller.
	fn acquire(&self, product_id: &ProductId) {
		{
			let mut ledger = self.ledger();
			let count = ledger.references.entry(product_id.clone()).or_insert(0);
			*count += 1;
			if *count != 1 {
				return;
			}
			// Started now, so a restart still waiting on its backoff has
			// nothing left to do.
			if let Some(run) = ledger.crashes.get_mut(product_id) {
				run.restart_pending = false;
			}
			ledger.request(product_id, WorkerTransition::Start);
		}
		self.drain();
	}

	/// Release one reference. The last one requests [`WorkerTransition::Stop`]
	/// through the installed controller. Releasing a product with no reference
	/// is a no-op.
	fn release(&self, product_id: &ProductId) {
		{
			let mut ledger = self.ledger();
			let Some(count) = ledger.references.get_mut(product_id) else {
				return;
			};
			if *count > 1 {
				*count -= 1;
				return;
			}
			// The last one: an entry is dropped rather than left at zero, so
			// every stored count is at least one and none of this can wrap.
			ledger.references.remove(product_id);
			ledger.request(product_id, WorkerTransition::Stop);
		}
		self.drain();
	}

	/// The host reports at `now_ms` that the product's worker stopped
	/// running without being asked to: it crashed, failed to boot or the
	/// system killed it. With no references held nothing needs it, and this
	/// is a no-op that answers `None`.
	///
	/// Otherwise the exit joins the product's run of crashes, which starts
	/// anew after [`CRASH_RUN_WINDOW_MS`] without one. The first crash of a
	/// run requests [`WorkerTransition::Start`] at once and answers `None`.
	/// A later one answers the wait after which the manager calls
	/// [`Self::restart`]: [`RESTART_BACKOFF_FIRST`], doubling with each
	/// crash up to [`RESTART_BACKOFF_LONGEST`]. The run's
	/// [`CRASH_NOTICE_AFTER`]th crash tells the host through
	/// [`WorkerController::worker_crashing`].
	pub(crate) fn exited(&self, product_id: &ProductId, now_ms: u64) -> Option<u64> {
		let wait_ms = {
			let mut ledger = self.ledger();
			if !ledger.references.contains_key(product_id) {
				return None;
			}
			let run = ledger.crashes.entry(product_id.clone()).or_insert(CrashRun {
				crashes: 0,
				backoff: Backoff::new(RESTART_BACKOFF_FIRST, RESTART_BACKOFF_LONGEST),
				last_exit_ms: now_ms,
				restart_pending: false,
			});
			if now_ms.saturating_sub(run.last_exit_ms) > CRASH_RUN_WINDOW_MS {
				run.crashes = 0;
				run.backoff.reset();
			}
			run.crashes = run.crashes.saturating_add(1);
			run.last_exit_ms = now_ms;
			let crashes = run.crashes;
			// The first crash of a run restarts at once.
			let wait_ms = (crashes > 1).then(|| run.backoff.next_pause().as_millis() as u64);
			run.restart_pending = wait_ms.is_some();
			if crashes == CRASH_NOTICE_AFTER {
				ledger.pending.push_back(LedgerEvent::Crashing(product_id.clone(), crashes));
			}
			if wait_ms.is_none() {
				ledger.request(product_id, WorkerTransition::Start);
			}
			wait_ms
		};
		self.drain();
		if let Some(wait_ms) = wait_ms {
			let manager = self.weak.clone();
			let product_id = product_id.clone();
			self.spawner.spawn(async move {
				futures_timer::Delay::new(Duration::from_millis(wait_ms)).await;
				if let Some(manager) = manager.upgrade() {
					manager.restart(&product_id);
				}
			});
		}
		wait_ms
	}

	/// Restart a crashed worker once its backoff has passed: requests
	/// [`WorkerTransition::Start`] unless nothing holds the worker any more
	/// or it was started meanwhile.
	fn restart(&self, product_id: &ProductId) {
		{
			let mut ledger = self.ledger();
			let held = ledger.references.contains_key(product_id);
			let Some(run) = ledger.crashes.get_mut(product_id) else {
				return;
			};
			if !core::mem::take(&mut run.restart_pending) || !held {
				return;
			}
			ledger.request(product_id, WorkerTransition::Start);
		}
		self.drain();
	}

	/// Install the host's controller for every transition the manager requests.
	/// Set-once, so a host cannot be swapped out from under a live reference.
	/// Returns whether this call installed it.
	///
	/// Anything that crossed zero before this is still queued and is delivered
	/// now: the counts that produced it stand, so dropping it would leave the
	/// manager holding a reference the host was never told to start.
	#[must_use]
	pub fn install_worker_controller(&self, controller: Arc<dyn WorkerController>) -> bool {
		if self.controller.set(controller).is_err() {
			return false;
		}
		self.drain();
		true
	}

	/// References currently held on a product's worker.
	#[cfg(test)]
	pub fn count(&self, product_id: &ProductId) -> usize {
		self.ledger().references.get(product_id).copied().unwrap_or(0)
	}

	/// Request queued transitions through the controller, one thread at a time and in
	/// the order the counts produced them.
	///
	/// The controller is a host callback across a UniFFI or wasm boundary, so it
	/// may take a reference of its own before it returns. Calling it under the
	/// ledger mutex would deadlock on that, and dropping the mutex before
	/// calling it lets two threads deliver in the opposite order to the one
	/// their counts crossed zero in. Queueing under the mutex fixes the order,
	/// and a single draining thread delivers the queue with no lock held: a
	/// re-entrant acquire or release from inside the controller appends and
	/// returns, leaving the delivery to the drain already in progress.
	///
	/// A [`DrainGuard`] clears `draining` when this scope exits, including by
	/// an unwinding panic from the controller, so a delivery that panics still
	/// leaves the manager able to drain the transitions still queued behind
	/// it. The panic itself is not caught here: it keeps unwinding into
	/// whichever `acquire` or `release` call triggered this drain.
	fn drain(&self) {
		// Nothing to deliver to yet. The queue keeps its order and its
		// contents until a controller is installed, which drains it.
		let Some(controller) = self.controller.get() else {
			return;
		};
		{
			let mut ledger = self.ledger();
			if ledger.draining {
				return;
			}
			ledger.draining = true;
		}
		let mut guard = DrainGuard { manager: self, armed: true };
		loop {
			let next = {
				let mut ledger = self.ledger();
				let Some(next) = ledger.pending.pop_front() else {
					// Clearing the flag under the same lock that found the
					// queue empty is what makes stopping safe. Clearing it
					// after the unlock leaves a gap in which another thread
					// queues a transition, sees a drain still in progress and
					// returns, and then finds no drain left to deliver it.
					ledger.draining = false;
					guard.armed = false;
					return;
				};
				next
			};
			match next {
				LedgerEvent::Transition(product_id, transition) => {
					controller.request_worker_transition(&product_id, transition)
				},
				LedgerEvent::Crashing(product_id, crashes) => {
					controller.worker_crashing(&product_id, crashes)
				},
			}
		}
	}
}

/// Clears [`WorkerLedger::draining`] for a drain that ends without clearing it
/// itself, which is a delivery unwinding out of a controller panic, so the
/// transitions queued behind it stay drainable by the next `acquire` or
/// `release`. A drain that runs the queue dry clears the flag under the lock
/// and disarms this guard.
///
/// This protects only an unwinding panic. `truapi` also builds for
/// `wasm32-unknown-unknown`, where a trap has no unwind to run this guard's
/// `Drop`: a controller that traps on that target still leaves `draining` set.
struct DrainGuard<'a> {
	manager: &'a WorkerManager,
	armed: bool,
}

impl Drop for DrainGuard<'_> {
	fn drop(&mut self) {
		if self.armed {
			self.manager.ledger().draining = false;
		}
	}
}

#[cfg(test)]
mod tests;
