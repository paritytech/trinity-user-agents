//! The finalized scan: reads the finalized blocks of every chain with live
//! transactions as the chain reports them, so a search finds them in
//! [`Scanned`](crate::durable::search::Scanned) without asking the node again.

use std::{collections::HashMap, sync::Arc};

use futures::{
	future::AbortRegistration,
	stream::{self, SelectAll, StreamExt},
};
use subxt::utils::H256;

use super::{DurableTxEngine, executor::Worker};
use crate::durable::dao;

impl DurableTxEngine {
	/// Scans each chain while it has live transactions, until the engine is
	/// dropped. Called once, by the constructor.
	pub fn start_scan(self: &Arc<Self>, registration: AbortRegistration) {
		let mut live = dao::observe_live_transaction_domains(&self.db).fuse();
		let (engine, scanned) = (Arc::downgrade(self), self.scanned.clone());
		let task = async move {
			let mut scans: HashMap<H256, Worker> = HashMap::new();
			let mut bodies = SelectAll::new();
			loop {
				let read = futures::select! {
					read = live.next() => read,
					(genesis, (block, body)) = bodies.select_next_some() => {
						scanned.record(genesis, block, body);
						continue;
					},
				};
				let (Some(read), Some(engine)) = (read, engine.upgrade()) else { return };
				let Ok(domains) = read else { continue };
				let chains = engine.chains_of(&domains);
				scans.retain(|genesis, _| chains.contains(genesis));
				for genesis in chains {
					scans.entry(genesis).or_insert_with(|| {
						let finalized = engine.blocks.finalized_bodies(genesis);
						let (scan, abort) = stream::abortable(finalized.map(move |read| (genesis, read)));
						bodies.push(scan);
						Worker(abort)
					});
				}
			}
		};
		self.spawn_abortable(task, registration);
	}
}
