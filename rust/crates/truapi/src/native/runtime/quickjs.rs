//! Runs one product's bundled JavaScript on its own interpreter thread.

mod engine;
mod transport;

use super::{HostRejection, NativeProductExecution};
use crate::{BackgroundTask, FrameSink, ProductRuntimeError, runtime::worker_manager};
use std::{
	sync::{
		Arc, OnceLock,
		mpsc::{self, SyncSender},
	},
	thread,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const EVENTS_LIMIT: usize = 1024;
const FRAME_LIMIT: usize = 8 * 1024 * 1024;
const QUEUE_BYTES: usize = 16 * 1024 * 1024;
const MODULE_LIMIT: usize = 16 * 1024 * 1024;

enum Event {
	Frame(Vec<u8>, OwnedSemaphorePermit),
	Failed(ProductRuntimeError),
	Wake,
}

enum Stop {
	Cancelled,
	Overflow,
}

struct Inbox {
	events: SyncSender<Event>,
	budget: Arc<Semaphore>,
	stopped: OnceLock<Stop>,
}

impl Inbox {
	fn stop(&self, cause: Stop) {
		let _ = self.stopped.set(cause);
		let _ = self.events.try_send(Event::Wake);
	}

	fn push(&self, event: Event) {
		if self.events.try_send(event).is_err() {
			self.stop(Stop::Overflow);
		}
	}
}

impl FrameSink for Inbox {
	fn emit_frame(&self, frame: Vec<u8>) {
		if let Some(permit) = reserve(&self.budget, frame.len()) {
			self.push(Event::Frame(frame, permit));
		} else {
			self.stop(Stop::Overflow);
		}
	}
}

fn reserve(budget: &Arc<Semaphore>, size: usize) -> Option<OwnedSemaphorePermit> {
	if size > FRAME_LIMIT {
		return None;
	}
	budget.clone().try_acquire_many_owned(u32::try_from(size).ok()?).ok()
}

/// Owns the interpreter's interrupt handle and its in-process TrUAPI connection.
///
/// Releasing the execution interrupts running JavaScript and wakes a waiting interpreter.
pub struct QuickJsWorker {
	inbox: Arc<Inbox>,
	_dispatch: BackgroundTask,
}

impl Drop for QuickJsWorker {
	fn drop(&mut self) {
		self.inbox.stop(Stop::Cancelled);
	}
}

impl QuickJsWorker {
	/// Observe the interpreter's lifetime without keeping its inbox alive.
	#[cfg(test)]
	pub fn exited(&self) -> impl Fn() -> bool + use<> {
		let inbox = Arc::downgrade(&self.inbox);
		move || inbox.upgrade().is_none()
	}

	/// Connect the SDK to the worker's own product services and evaluate its entry module.
	///
	/// Rejects invalid source and retired executions. Once the thread starts, it reports
	/// readiness or failure to the manager on the original attempt.
	pub fn start(
		owner: &NativeProductExecution,
		entry: String,
		source: Vec<u8>,
	) -> Result<Self, HostRejection> {
		let execution = owner.worker.as_ref().ok_or_else(|| HostRejection::Rejected {
			reason: "QuickJS requires a worker execution".into(),
		})?;
		if source.len() > MODULE_LIMIT {
			return Err(HostRejection::Rejected { reason: "QuickJS module exceeds 16 MiB".into() });
		}
		let source = String::from_utf8(source).map_err(|error| HostRejection::Rejected {
			reason: format!("invalid JavaScript module encoding: {error}"),
		})?;
		let (sender, events) = mpsc::sync_channel(EVENTS_LIMIT);
		let inbox = Arc::new(Inbox {
			events: sender,
			budget: Arc::new(Semaphore::new(QUEUE_BYTES)),
			stopped: OnceLock::new(),
		});
		let product = owner.runtime.connect_worker(
			execution,
			owner.transport.adapters.clone(),
			inbox.clone(),
		)?;
		let (outbound, dispatch) = transport::start(product, inbox.clone(), &owner.spawner);
		let worker = Self { inbox: inbox.clone(), _dispatch: dispatch };
		let attempt = worker_manager::attempt(execution).clone();
		thread::Builder::new()
			.name("truapi-quickjs".into())
			.spawn(move || {
				let result = engine::run(&inbox, events, outbound, entry, source, &attempt);
				match inbox.stopped.get() {
					Some(Stop::Cancelled) => {},
					Some(Stop::Overflow) => {
						attempt.failed("QuickJS inbound queue exceeded its budget");
					},
					None => {
						if let Err(error) = result {
							attempt.failed(&error.to_string());
						}
					},
				}
			})
			.map_err(|error| HostRejection::Rejected { reason: error.to_string() })?;
		Ok(worker)
	}
}
