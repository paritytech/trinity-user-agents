//! Claims, retries and platform control for a host's product workers.

use std::{
	collections::{HashMap, VecDeque},
	sync::{Arc, Mutex, MutexGuard, OnceLock},
};

use core::time::Duration;

use crate::{platform::ProductId, runtime::RuntimeServices, time::Backoff};

/// What the host does with a product's worker after demand on it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerTransition {
	/// Demand went from none to some: the host starts the worker.
	Start,
	/// Demand went from some to none: the host may stop the worker.
	Stop,
}

/// Runs product workers for the manager. The manager delivers requests in order
/// across claims, releases, reloads and retries.
pub trait WorkerPlatform: Send + Sync {
	/// Start the identified attempt for a product with demand.
	fn start_worker(&self, product_id: &ProductId, attempt_id: u64);

	/// Stop the product's current attempt.
	fn stop_worker(&self, product_id: &ProductId);

	/// Prepare a claimed product for the replacement start that follows.
	fn prepare_reload(&self, product_id: &ProductId) {
		self.stop_worker(product_id);
	}

	/// The product's worker crashed `crashes` times in a row while it was
	/// needed, so the host tells the user it is not working. The core keeps
	/// starting it again, waiting longer each time.
	fn worker_crashing(&self, _product_id: &ProductId, _crashes: u32) {}
}

/// An attempt that ran and exits more than this long after the previous exit
/// starts a new run of crashes, in milliseconds.
const CRASH_RUN_WINDOW_MS: u64 = 60_000;
/// The wait before restarting a worker after its second crash in a run; it
/// doubles with each further crash.
const RESTART_BACKOFF_FIRST: Duration = Duration::from_secs(1);
/// The longest wait before restarting a crashed worker.
const RESTART_BACKOFF_LONGEST: Duration = Duration::from_secs(5 * 60);
/// The crash in a run on which the host is told the worker is not working.
const CRASH_NOTICE_AFTER: u32 = 3;

/// What the ledger reports to the host, in the order it happened.
enum LedgerEvent {
	Start { product_id: ProductId, attempt_id: u64 },
	Stop { product_id: ProductId },
	PrepareReload { product_id: ProductId },
	Crashing { product_id: ProductId, consecutive_crashes: u32 },
}

/// A product's run of crashes.
struct CrashRun {
	/// Crashes in the run so far.
	crashes: u32,
	/// The waits before the run's next restarts.
	backoff: Backoff,
	/// When the last one was reported, in Unix milliseconds.
	last_exit_ms: u64,
}

/// The holds on one product's worker, the attempt started for them and its
/// current run of crashes.
#[derive(Default)]
struct Demand {
	/// Live [`crate::WorkerHold`]s. Core operations and host modalities each
	/// take their own, so the first one starts the worker and dropping the
	/// last one stops it.
	count: usize,
	/// ID of the latest attempt started for these holds. Reports from older
	/// attempts are ignored.
	attempt_id: u64,
	/// Whether that attempt has run, as [`WorkerManager::running`] reported.
	ran: bool,
	/// The current run of crashes, if any. It ends with the last hold or a
	/// reload, and [`WorkerManager::exited`] starts a new one after a quiet
	/// [`CRASH_RUN_WINDOW_MS`].
	crash_run: Option<CrashRun>,
}

/// Counts and the transitions they have produced but not yet reported.
#[derive(Default)]
struct WorkerLedger {
	/// Reference counts keyed by product id. A product with no references has
	/// no entry.
	references: HashMap<ProductId, Demand>,
	/// Shared across products so each worker boot has a distinct ID within the session.
	last_attempt_id: u64,
	/// Set once by [`WorkerManager::shutdown`]. A hold taken afterwards counts
	/// for nothing, so no worker starts after the session ended.
	closed: bool,
	/// Events in ledger order, waiting for the draining thread.
	pending: VecDeque<LedgerEvent>,
	/// Whether a thread is already draining `pending`.
	draining: bool,
}

impl WorkerLedger {
	/// Queue asking the host to move `product_id`'s worker by `transition`.
	fn request(&mut self, product_id: &ProductId, transition: WorkerTransition) {
		match transition {
			WorkerTransition::Start => {
				self.last_attempt_id += 1;
				let attempt_id = self.last_attempt_id;
				let demand = self.references.get_mut(product_id).expect("start requires demand");
				demand.attempt_id = attempt_id;
				demand.ran = false;
				self.pending
					.push_back(LedgerEvent::Start { product_id: product_id.clone(), attempt_id });
			},
			WorkerTransition::Stop => {
				self.pending.push_back(LedgerEvent::Stop { product_id: product_id.clone() })
			},
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
/// Names the native platform while keeping its session and registry private to the native host.
pub trait NativeWorkerHost {
	type Platform: WorkerPlatform;
}

#[cfg(not(target_arch = "wasm32"))]
type NativePlatform = <crate::native::NativeTrUApiHostRuntime as NativeWorkerHost>::Platform;

enum InstalledPlatform {
	Host(Arc<dyn WorkerPlatform>),
	#[cfg(not(target_arch = "wasm32"))]
	Native(NativePlatform),
}

impl InstalledPlatform {
	fn as_platform(&self) -> &dyn WorkerPlatform {
		match self {
			Self::Host(platform) => platform.as_ref(),
			#[cfg(not(target_arch = "wasm32"))]
			Self::Native(platform) => platform,
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
/// Install the native platform and deliver any starts already requested by core operations.
#[must_use]
pub fn install_native_platform(manager: &WorkerManager, platform: NativePlatform) -> bool {
	manager.install(InstalledPlatform::Native(platform))
}

#[cfg(not(target_arch = "wasm32"))]
/// The native platform installed for this host.
pub fn native_platform(manager: &WorkerManager) -> Option<&NativePlatform> {
	match manager.platform.get()? {
		InstalledPlatform::Native(platform) => Some(platform),
		InstalledPlatform::Host(_) => None,
	}
}

/// Owns worker demand, retry policy and the platform for one host.
#[derive(Default)]
pub struct WorkerManager {
	ledger: Mutex<WorkerLedger>,
	platform: OnceLock<InstalledPlatform>,
}

impl WorkerManager {
	fn ledger(&self) -> MutexGuard<'_, WorkerLedger> {
		self.ledger.lock().expect("worker ledger mutex poisoned")
	}

	/// Take one reference on the product's worker. The first one requests
	/// [`WorkerTransition::Start`] through the installed platform.
	pub fn acquire(&self, product_id: &ProductId) {
		{
			let mut state = self.ledger();
			if state.closed {
				return;
			}
			let demand = state.references.entry(product_id.clone()).or_default();
			demand.count += 1;
			if demand.count != 1 {
				return;
			}
			state.request(product_id, WorkerTransition::Start);
		}
		self.drain();
	}

	/// Release one reference. The last one requests [`WorkerTransition::Stop`]
	/// through the installed platform and ends the product's run of crashes,
	/// which belongs to the holds that suffered it. Releasing a product with
	/// no reference is a no-op.
	pub fn release(&self, product_id: &ProductId) {
		{
			let mut state = self.ledger();
			let Some(demand) = state.references.get_mut(product_id) else {
				return;
			};
			if demand.count > 1 {
				demand.count -= 1;
				return;
			}
			// The last one: an entry is dropped rather than left at zero, so
			// every stored count is at least one and none of this can wrap.
			state.references.remove(product_id);
			state.request(product_id, WorkerTransition::Stop);
		}
		self.drain();
	}

	/// The host reports at `now_ms` that the product's worker stopped
	/// running without being asked to: it crashed, failed to boot or the
	/// system killed it. With no references held nothing needs it, and this
	/// is a no-op that answers `None`. So is a report from an attempt that
	/// has been replaced.
	///
	/// Otherwise the exit joins the product's run of crashes, which starts
	/// anew after [`CRASH_RUN_WINDOW_MS`] without one if the attempt ran. An
	/// attempt that never ran always joins, since the time it took to fail
	/// says nothing about the worker being well. The first crash of a
	/// run requests [`WorkerTransition::Start`] at once and answers `None`.
	/// A later one answers the wait before the caller calls
	/// [`Self::restart`]: [`RESTART_BACKOFF_FIRST`], doubling with each
	/// crash up to [`RESTART_BACKOFF_LONGEST`]. The run's
	/// [`CRASH_NOTICE_AFTER`]th crash tells the host through
	/// [`WorkerPlatform::worker_crashing`].
	fn exited(&self, product_id: &ProductId, attempt_id: u64, now_ms: u64) -> Option<u64> {
		let wait_ms = {
			let mut state = self.ledger();
			let demand = state.references.get_mut(product_id)?;
			if attempt_id != demand.attempt_id {
				return None;
			}
			let ran = demand.ran;
			let over = |run: &CrashRun| {
				ran && now_ms.saturating_sub(run.last_exit_ms) > CRASH_RUN_WINDOW_MS
			};
			if demand.crash_run.as_ref().is_some_and(over) {
				demand.crash_run = None;
			}
			let run = demand.crash_run.get_or_insert_with(|| CrashRun {
				crashes: 0,
				backoff: Backoff::new(RESTART_BACKOFF_FIRST, RESTART_BACKOFF_LONGEST),
				last_exit_ms: now_ms,
			});
			run.crashes = run.crashes.saturating_add(1);
			run.last_exit_ms = now_ms;
			let consecutive_crashes = run.crashes;
			// The first crash of a run restarts at once.
			let wait_ms =
				(consecutive_crashes > 1).then(|| run.backoff.next_pause().as_millis() as u64);
			if consecutive_crashes == CRASH_NOTICE_AFTER {
				state.pending.push_back(LedgerEvent::Crashing {
					product_id: product_id.clone(),
					consecutive_crashes,
				});
			}
			if wait_ms.is_none() {
				state.request(product_id, WorkerTransition::Start);
			}
			wait_ms
		};
		self.drain();
		wait_ms
	}

	/// Restart a crashed worker once its backoff has passed: requests
	/// [`WorkerTransition::Start`] unless nothing holds the worker any more
	/// or it was started meanwhile.
	fn restart(&self, product_id: &ProductId, attempt_id: u64) {
		{
			let mut state = self.ledger();
			let Some(demand) = state.references.get(product_id) else { return };
			if attempt_id != demand.attempt_id {
				return;
			}
			state.request(product_id, WorkerTransition::Start);
		}
		self.drain();
	}

	/// The host reports that this attempt of the product's worker runs.
	///
	/// A report from an attempt that has been replaced is ignored.
	pub fn running(&self, product_id: &ProductId, attempt_id: u64) {
		let mut state = self.ledger();
		let current = state
			.references
			.get_mut(product_id)
			.filter(|demand| demand.attempt_id == attempt_id);
		if let Some(demand) = current {
			demand.ran = true;
		}
	}

	/// Whether this specific attempt still serves current demand.
	pub fn is_current(&self, product_id: &ProductId, attempt_id: u64) -> bool {
		self.ledger()
			.references
			.get(product_id)
			.is_some_and(|demand| demand.attempt_id == attempt_id)
	}

	/// Restart a referenced product after an update, preserving its consumers.
	pub fn reload(&self, product_id: &ProductId) {
		{
			let mut state = self.ledger();
			let Some(demand) = state.references.get_mut(product_id) else { return };
			demand.crash_run = None;
			state
				.pending
				.push_back(LedgerEvent::PrepareReload { product_id: product_id.clone() });
			state.request(product_id, WorkerTransition::Start);
		}
		self.drain();
	}

	/// Release all session demand and refuse subsequent acquisitions and restarts.
	pub fn shutdown(&self) {
		{
			let mut state = self.ledger();
			if !state.closed {
				state.closed = true;
				for product_id in core::mem::take(&mut state.references).into_keys() {
					state.request(&product_id, WorkerTransition::Stop);
				}
			}
		}
		self.drain();
		#[cfg(not(target_arch = "wasm32"))]
		if let Some(platform) = native_platform(self) {
			platform.end_session();
		}
	}

	/// Install the worker platform and deliver requests queued before installation.
	/// Returns true for the first installation. Later calls keep the installed platform.
	#[must_use]
	pub fn install_platform(&self, platform: Arc<dyn WorkerPlatform>) -> bool {
		self.install(InstalledPlatform::Host(platform))
	}

	fn install(&self, platform: InstalledPlatform) -> bool {
		if self.platform.set(platform).is_err() {
			return false;
		}
		self.drain();
		true
	}

	/// References currently held on a product's worker.
	#[cfg(test)]
	pub fn count(&self, product_id: &ProductId) -> usize {
		self.ledger().references.get(product_id).map_or(0, |demand| demand.count)
	}

	/// Whether the product's current attempt was reported as running.
	#[cfg(test)]
	pub fn ran(&self, product_id: &ProductId) -> bool {
		self.ledger().references.get(product_id).is_some_and(|demand| demand.ran)
	}

	/// Request queued transitions through the platform, one thread at a time and in
	/// the order the counts produced them.
	///
	/// The platform is a host callback across a UniFFI or wasm boundary, so it
	/// may take a reference of its own before it returns. Calling it under the
	/// ledger mutex would deadlock on that, and dropping the mutex before
	/// calling it lets two threads deliver in the opposite order to the one
	/// their counts crossed zero in. Queueing under the mutex fixes the order,
	/// and a single draining thread delivers the queue with no lock held: a
	/// re-entrant acquire or release from inside the platform appends and
	/// returns, leaving the delivery to the drain already in progress.
	///
	/// A [`DrainGuard`] clears `draining` when this scope exits, including by
	/// an unwinding panic from the platform, so a delivery that panics still
	/// leaves the ledger able to drain the transitions still queued behind
	/// it. The panic itself is not caught here: it keeps unwinding into
	/// whichever `acquire` or `release` call triggered this drain.
	fn drain(&self) {
		// Nothing to deliver to yet. The queue keeps its order and its
		// contents until a platform is installed, which drains it.
		let Some(platform) = self.platform.get().map(InstalledPlatform::as_platform) else {
			return;
		};
		{
			let mut state = self.ledger();
			if state.draining {
				return;
			}
			state.draining = true;
		}
		let mut guard = DrainGuard { manager: self, armed: true };
		loop {
			let next = {
				let mut state = self.ledger();
				let Some(next) = state.pending.pop_front() else {
					// Clearing the flag under the same lock that found the
					// queue empty is what makes stopping safe. Clearing it
					// after the unlock leaves a gap in which another thread
					// queues a transition, sees a drain still in progress and
					// returns, and then finds no drain left to deliver it.
					state.draining = false;
					guard.armed = false;
					return;
				};
				next
			};
			match next {
				LedgerEvent::Start { product_id, attempt_id } => {
					platform.start_worker(&product_id, attempt_id)
				},
				LedgerEvent::Stop { product_id } => platform.stop_worker(&product_id),
				LedgerEvent::PrepareReload { product_id } => platform.prepare_reload(&product_id),
				LedgerEvent::Crashing { product_id, consecutive_crashes } => {
					platform.worker_crashing(&product_id, consecutive_crashes)
				},
			}
		}
	}
}

/// Clears [`WorkerLedger::draining`] for a drain that ends without clearing it
/// itself, which is a delivery unwinding out of a platform panic, so the
/// transitions queued behind it stay drainable by the next `acquire` or
/// `release`. A drain that runs the queue dry clears the flag under the lock
/// and disarms this guard.
///
/// This protects only an unwinding panic. `truapi` also builds for
/// `wasm32-unknown-unknown`, where a trap has no unwind to run this guard's
/// `Drop`: a platform that traps on that target still leaves `draining` set.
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

impl RuntimeServices {
	/// Retry while demand remains and `attempt` is still the product's current one.
	pub fn worker_attempt_exited(self: &Arc<Self>, product_id: &ProductId, attempt: u64) {
		let Some(wait_ms) =
			self.workers().exited(product_id, attempt, crate::current_unix_millis())
		else {
			return;
		};
		let services = Arc::downgrade(self);
		let product_id = product_id.clone();
		self.spawner.spawn(async move {
			futures_timer::Delay::new(Duration::from_millis(wait_ms)).await;
			if let Some(services) = services.upgrade() {
				services.workers().restart(&product_id, attempt);
			}
		});
	}
}

#[cfg(test)]
mod tests;
