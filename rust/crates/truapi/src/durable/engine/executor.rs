//! The submission executor: builds every transaction waiting for its policy,
//! with one worker per domain, started by one builder task that runs as long
//! as the engine.

mod attempt;
mod backoff;
mod domain_run;
mod schedule;

#[cfg(test)]
mod tests;

pub use backoff::MAX_REBUILD_COOLDOWN;

use core::future::Future;
use std::{
	collections::{HashMap, HashSet},
	sync::{Arc, Weak},
};

use futures::{
	channel::mpsc::{self, UnboundedReceiver, UnboundedSender},
	future::{AbortHandle, AbortRegistration, Abortable, FutureExt},
	stream::{BoxStream, StreamExt},
};
use tracing::{error, warn};

use super::DurableTxEngine;
use crate::{
	durable::{dao, model::DomainId},
	store::DbError,
};
use domain_run::DomainRun;

/// The executor's builder task, which runs as long as the engine. Held in
/// memory only: after a restart every waiting row is simply built again.
pub struct SubmissionExecutor(AbortHandle);

impl SubmissionExecutor {
	/// An executor whose builder [`DurableTxEngine::start_builder`] starts
	/// with the returned registration.
	pub fn new() -> (Self, AbortRegistration) {
		let (builder, registration) = AbortHandle::new_pair();
		(Self(builder), registration)
	}
}

/// Stops the builder and with it every worker, leaving the rows they worked
/// on waiting.
impl Drop for SubmissionExecutor {
	fn drop(&mut self) {
		self.0.abort();
	}
}

impl DurableTxEngine {
	/// Builds every transaction waiting for its policy, now and whenever more
	/// are deferred or handed back, until the engine is dropped. Called once,
	/// by the constructor.
	pub fn start_builder(self: &Arc<Self>, registration: AbortRegistration) {
		let waiting = dao::observe_released_domains(&self.db);
		let task = Builder::new(Arc::downgrade(self)).run(waiting);
		self.spawn_abortable(task, registration);
	}

	/// Spawns `task`, stopped by the handle paired with `registration`.
	fn spawn_abortable(
		&self,
		task: impl Future<Output = ()> + Send + 'static,
		registration: AbortRegistration,
	) {
		let abortable = Abortable::new(task, registration).map(|_| ());
		self.spawner.spawn(abortable);
	}
}

/// A running worker. Dropping it stops the worker, so stopping the builder,
/// which owns every worker, stops them all.
struct Worker(AbortHandle);

impl Drop for Worker {
	fn drop(&mut self) {
		self.0.abort();
	}
}

/// What the builder reacts to, one at a time.
enum BuilderEvent {
	/// The rows waiting to be built that no dependency blocks changed: the
	/// domain of each.
	Waiting(Result<Vec<DomainId>, DbError>),
	/// The worker of this domain found no waiting row and returned.
	Finished(DomainId),
}

/// The only task that starts and stops workers, so a domain never has two
/// and a domain with waiting rows always has one.
struct Builder {
	engine: Weak<DurableTxEngine>,
	workers: HashMap<DomainId, Worker>,
	/// The domains of the latest rows to build.
	waiting: HashSet<DomainId>,
	finished_tx: UnboundedSender<DomainId>,
	finished_rx: UnboundedReceiver<DomainId>,
}

impl Builder {
	fn new(engine: Weak<DurableTxEngine>) -> Self {
		let (finished_tx, finished_rx) = mpsc::unbounded();
		Self { engine, workers: HashMap::new(), waiting: HashSet::new(), finished_tx, finished_rx }
	}

	/// Handles every change of `waiting` and every finished worker until the
	/// engine is dropped. The waiting rows stay observable while the
	/// database is open, which is as long as the engine lives.
	async fn run(mut self, waiting: BoxStream<'static, Result<Vec<DomainId>, DbError>>) {
		let mut waiting = waiting.fuse();
		loop {
			let event = futures::select! {
				read = waiting.next() => match read {
					Some(read) => BuilderEvent::Waiting(read),
					None => {
						error!("durable submissions can no longer be observed");
						crate::logging::CoreEvent::new(crate::markers::DURABLE_SUBMISSIONS_UNOBSERVABLE).emit();
						return;
					},
				},
				domain = self.finished_rx.select_next_some() => BuilderEvent::Finished(domain),
			};
			let Some(engine) = self.engine.upgrade() else {
				return;
			};
			self.handle(&engine, event);
		}
	}

	/// Starts a worker for every domain with rows to build that has none,
	/// unless the domain is not registered. A finished worker's domain is
	/// started again when the latest rows still wait in it: those rows may
	/// have been deferred after the worker's last read.
	fn handle(&mut self, engine: &Arc<DurableTxEngine>, event: BuilderEvent) {
		match event {
			BuilderEvent::Waiting(Ok(domains)) => {
				self.waiting = domains.into_iter().collect();
				for domain in self.waiting.clone() {
					self.start_if_idle(engine, domain);
				}
			},
			BuilderEvent::Waiting(Err(error)) => {
				warn!(%error, "durable submissions could not be read")
			},
			BuilderEvent::Finished(domain) => {
				self.workers.remove(&domain);
				if self.waiting.contains(&domain) {
					self.start_if_idle(engine, domain);
				}
			},
		}
	}

	fn start_if_idle(&mut self, engine: &Arc<DurableTxEngine>, domain: DomainId) {
		if self.workers.contains_key(&domain) {
			return;
		}
		let Some(run) = DomainRun::new(engine, domain.clone(), self.finished_tx.clone()) else {
			return;
		};
		let (abort, registration) = AbortHandle::new_pair();
		self.workers.insert(domain, Worker(abort));
		engine.spawn_abortable(run.run_until_drained(), registration);
	}
}
