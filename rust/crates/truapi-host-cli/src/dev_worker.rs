//! The Worker of the product that `truapi-host dev` serves, under the core's
//! worker lifecycle.
//!
//! On a phone the core asks the host to start a product's Worker when
//! something needs it, and the host starts it. In `dev` the chat page runs the
//! Worker, so the engine here cannot start one: it keeps the attempt the core
//! started until a Worker connection of the page serves it. A connection that
//! finds no attempt asks the core to replace the Worker, as an update does, so
//! each connection the page opens is the Worker the core tracks. The
//! connection holds the Worker while it is open, and the core sees it
//! `Running` once it handshakes. When the connection closes, its attempt
//! fails, and the core starts again for whoever still holds the Worker: the
//! next connection of the page serves that attempt.

use std::{
	sync::{Arc, OnceLock, Weak},
	time::Duration,
};

use futures::channel::mpsc;
use tokio::sync::{Mutex, watch};
use truapi::{
	HostRuntime, ProductRuntime, SigningHost, WorkerAttempt, WorkerEngine, WorkerExecution,
	WorkerHold, WorkerLaunch, WorkerOpenError, WorkerState, WorkerTransport, platform::ProductId,
};

/// How long a connection waits for the attempt it asked the core for. The core
/// starts it at once; the wait covers a start that another thread hands to the
/// engine.
const ATTEMPT_WAIT: Duration = Duration::from_secs(2);

/// The attempt the core started that no connection serves yet.
type PendingAttempt = watch::Sender<Option<Arc<WorkerAttempt>>>;

/// The engine of the Worker that the chat page runs.
pub struct DevWorkerEngine {
	product_id: ProductId,
	host: OnceLock<Weak<HostRuntime<SigningHost>>>,
	pending: PendingAttempt,
	page: Mutex<Option<String>>,
}

/// A Worker connection of the page that serves the core's attempt.
pub struct BoundWorker {
	/// The runtime of the connection.
	pub runtime: ProductRuntime,
	/// Signals that the core has closed this execution.
	pub closed: watch::Receiver<bool>,
	/// Keep it for as long as the connection is open.
	pub binding: WorkerBinding,
}

/// Holds the Worker for one open connection. Dropping it releases the hold
/// and fails the attempt the connection served, so the core starts again for
/// whoever still holds the Worker.
pub struct WorkerBinding {
	hold: WorkerHold,
	attempt: Arc<WorkerAttempt>,
}

impl Drop for WorkerBinding {
	fn drop(&mut self) {
		// Released first: when no one else holds the Worker, the core stops
		// it rather than starting it again.
		self.hold.release();
		self.attempt.failed("the chat page closed the Worker connection");
	}
}

/// Ends a Worker connection of the page when the core closes the execution it
/// serves.
struct ConnectionTransport(watch::Sender<bool>);

impl WorkerTransport for ConnectionTransport {
	fn close(&self) {
		self.0.send_replace(true);
	}
}

/// What the core started, until it stops it or a connection serves it.
struct Launch {
	pending: PendingAttempt,
	id: u64,
}

impl WorkerLaunch for Launch {
	fn stop(&self) {
		self.pending.send_if_modified(|slot| {
			let stopped = slot.as_ref().is_some_and(|attempt| attempt.id() == self.id);
			if stopped {
				*slot = None;
			}
			stopped
		});
	}
}

impl DevWorkerEngine {
	/// The engine of the Worker of `product_id`.
	pub fn new(product_id: ProductId) -> Arc<Self> {
		Arc::new(Self {
			product_id,
			host: OnceLock::new(),
			pending: watch::channel(None).0,
			page: Mutex::new(None),
		})
	}

	/// Start the Worker of `host` for its core from now on. Once: answers
	/// whether this call installed the engine.
	pub fn install(self: &Arc<Self>, host: &Arc<HostRuntime<SigningHost>>) -> bool {
		self.host.get().is_none() &&
			host.workers().install_engine(self.clone()) &&
			self.host.set(Arc::downgrade(host)).is_ok()
	}

	/// The states of the Worker as the core sees it, the current one first.
	/// `None` until the engine is installed.
	pub fn observe(&self) -> Option<mpsc::UnboundedReceiver<WorkerState>> {
		let host = self.host.get()?.upgrade()?;
		Some(host.workers().observe(&self.product_id))
	}

	/// Give a new bridge its own Worker URL query.
	///
	/// The bridge redials when its connection closes. Only the newest bridge
	/// may reconnect, even across restarts on the same port.
	pub async fn new_page(&self) -> anyhow::Result<String> {
		let mut bytes = [0; 16];
		getrandom::getrandom(&mut bytes).map_err(|error| anyhow::anyhow!("page id: {error}"))?;
		let query = format!("page={}", hex::encode(bytes));
		*self.page.lock().await = Some(query.clone());
		Ok(query)
	}

	/// Serve the core's attempt with a Worker connection the page opened.
	///
	/// Reject obsolete pages and failed attempts rather than running a
	/// second Worker outside the lifecycle.
	pub async fn connect(
		&self,
		product: &ProductId,
		query: Option<&str>,
		open: impl FnOnce(&Arc<WorkerExecution>) -> Result<ProductRuntime, WorkerOpenError>,
	) -> Result<BoundWorker, WorkerOpenError> {
		// Serialize taking an attempt and opening it with a competing reload.
		let page = self.page.lock().await;
		if product != &self.product_id || query != page.as_deref() {
			return Err(WorkerOpenError::Closed);
		}
		let host = self.host.get().and_then(Weak::upgrade).ok_or(WorkerOpenError::Closed)?;
		let hold = host.hold_worker(product).ok_or(WorkerOpenError::Closed)?;
		let attempt = self.next_attempt(&host).await.ok_or(WorkerOpenError::Closed)?;
		let (close, closed) = watch::channel(false);
		let transport: Arc<dyn WorkerTransport> = Arc::new(ConnectionTransport(close));
		let runtime = host.workers().open_execution(&attempt, |execution| {
			Ok::<_, WorkerOpenError>((open(execution)?, transport))
		})?;
		attempt.module_started();
		Ok(BoundWorker { runtime, closed, binding: WorkerBinding { hold, attempt } })
	}

	/// The attempt no connection serves yet, or a new one the core starts
	/// for this connection.
	async fn next_attempt(&self, host: &HostRuntime<SigningHost>) -> Option<Arc<WorkerAttempt>> {
		if let Some(attempt) = self.take() {
			return Some(attempt);
		}
		let mut started = self.pending.subscribe();
		host.workers().reload(&self.product_id);
		tokio::time::timeout(ATTEMPT_WAIT, started.wait_for(Option::is_some))
			.await
			.ok()?
			.ok()?;
		self.take()
	}

	fn take(&self) -> Option<Arc<WorkerAttempt>> {
		let mut taken = None;
		self.pending.send_if_modified(|slot| {
			taken = slot.take();
			false
		});
		taken
	}
}

impl WorkerEngine for DevWorkerEngine {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let id = attempt.id();
		if attempt.product() == &self.product_id {
			self.pending.send_replace(Some(attempt));
		} else {
			attempt.failed("truapi-host dev runs the Worker of the product it serves only");
		}
		Arc::new(Launch { pending: self.pending.clone(), id })
	}
}

#[cfg(test)]
mod tests;
