//! [`StoredEvidence`]: what the oracle knows about a pass besides what the chain shows.

use std::collections::HashSet;

use crate::{
	chain::Heads,
	coinage::{Snapshot, plugins::CoinageDeps, registration::RecordFacts},
	durable::{self, DurableTxEntry, DurableTxId},
	store::Db,
};

/// What the rules take from the store and the clock. It is the same for both heads.
pub struct StoredEvidence<'a> {
	/// The ledger.
	pub view: &'a Snapshot,
	/// The transactions that created an input for good, see [`read_settled_mints`].
	pub settled_mints: HashSet<DurableTxId>,
	/// The transactions whose loaded entries the chain must still list, see
	/// [`find_young_records`].
	pub young_records: HashSet<DurableTxId>,
	/// The coinage instance that the layer serves.
	pub instance: u32,
	/// The current time, in Unix seconds.
	pub now: u64,
}

impl<'a> StoredEvidence<'a> {
	/// The evidence about `transactions` at `heads`. `records` are those of them that the
	/// ledger `view` knows.
	pub async fn collect(
		deps: &CoinageDeps,
		view: &'a Snapshot,
		transactions: &[DurableTxEntry],
		records: &[&RecordFacts],
		heads: &Heads,
	) -> Self {
		let finalized = heads.finalized.number;
		Self {
			view,
			settled_mints: read_settled_mints(&deps.store, records, view, finalized).await,
			young_records: find_young_records(deps, transactions, heads.best.number),
			instance: deps.people.instance,
			now: (deps.clock)(),
		}
	}
}

/// The transactions that created an input of `records` for good. Each one succeeded
/// finally, and its validity window is closed at the block `finalized`. One whose window
/// cannot be read is left out.
async fn read_settled_mints(
	store: &Db,
	records: &[&RecordFacts],
	view: &Snapshot,
	finalized: u64,
) -> HashSet<DurableTxId> {
	let inputs = records.iter().flat_map(|facts| &facts.assets.inputs);
	let mints: HashSet<DurableTxId> = inputs
		.filter_map(|input| view.registrations().creator(input))
		.filter(|mint| mint.has_finally_succeeded())
		.map(|mint| mint.record)
		.collect();
	read_closed_transactions(store, mints, finalized).await
}

/// Those of `transactions` whose validity window is closed at the block `finalized`.
async fn read_closed_transactions(
	store: &Db,
	transactions: HashSet<DurableTxId>,
	finalized: u64,
) -> HashSet<DurableTxId> {
	let read = store.read(move |conn| {
		let is_closed = |id: &DurableTxId| match durable::entry(conn, *id) {
			Ok(Some(sent)) => finalized > sent.window.death(),
			Ok(None) | Err(_) => false,
		};
		Ok(transactions.into_iter().filter(is_closed).collect())
	});
	read.await.unwrap_or_default()
}

/// The records of `transactions` that were sent less than one ring lifetime before the
/// block `best`. The chain cannot have cleaned up a ring that they loaded an entry into.
/// Empty before the layer has started, when the lifetime is not known.
fn find_young_records(
	deps: &CoinageDeps,
	transactions: &[DurableTxEntry],
	best: u64,
) -> HashSet<DurableTxId> {
	let Some(layer) = deps.layer_state.current() else { return HashSet::new() };
	let config = layer.params.config();
	let is_young = |entry: &&DurableTxEntry| {
		let blocks = best.saturating_sub(entry.window.birth);
		let seconds = blocks.saturating_mul(config.block_time.as_secs());
		seconds < config.ring_lifetime.as_secs()
	};
	transactions.iter().filter(is_young).map(|entry| entry.id).collect()
}
