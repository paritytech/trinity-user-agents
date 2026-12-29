//! The completion oracle of the `coinage` domain: whether a sent transaction took effect.
//!
//! The durability layer looks for a sent transaction in the blocks of its validity
//! window. This oracle can answer without the block, from the coins and entries that the
//! chain shows. [`Judge`] holds the rules. They claim something only when the chain shows
//! it, so a read that failed proves nothing.

mod chain_reads;
mod judge;

use std::{
	collections::{HashMap, HashSet},
	sync::Arc,
};

use self::{
	chain_reads::ChainReads,
	judge::{Judge, Proof, StoredEvidence},
};
use super::CoinageDeps;
use crate::{
	chain::Heads,
	chain_runtime::RuntimeFailure,
	coinage::{
		Snapshot, assembly::AssetKeys, asset_reader::AssetReader, ledger, registration::RecordFacts,
	},
	durable::{self, CompletionOracle, DurableTxEntry, DurableTxId, HeadKind, PassScope},
	store::Db,
};

/// Proves transactions of the layer completed or not completed.
pub struct CoinageOracle(Arc<CoinageDeps>);

impl CoinageOracle {
	/// An oracle over `deps`.
	pub fn new(deps: Arc<CoinageDeps>) -> Self {
		Self(deps)
	}
}

/// Why no pass could be opened.
fn pass_failure(reason: impl core::fmt::Display) -> RuntimeFailure {
	RuntimeFailure::host_failure("coinage_open_pass", reason.to_string())
}

#[async_trait::async_trait]
impl CompletionOracle for CoinageOracle {
	async fn open_pass(
		&self,
		transactions: &[DurableTxEntry],
		heads: &Heads,
	) -> Result<Box<dyn PassScope>, RuntimeFailure> {
		let deps = &self.0;
		let view = deps.store.read(ledger::snapshot).await.map_err(pass_failure)?;
		let keys = AssetKeys::load(&*deps.seed).await.map_err(pass_failure)?;
		let sent = transactions.iter().filter_map(|tx| view.registrations().record(tx.id));
		let records: Vec<&RecordFacts> = sent.collect();

		let reader_at = |at| AssetReader::new(&deps.people, at, &keys);
		let finalized = ChainReads::read(&reader_at(heads.finalized.hash), &records, &view).await;
		let best = ChainReads::read(&reader_at(heads.best.hash), &records, &view).await;
		let evidence = StoredEvidence {
			view: &view,
			settled_mints: read_settled_mints(deps, &records, &view, heads.finalized.number).await,
			young_records: find_young_records(deps, transactions, heads.best.number),
			now: (deps.clock)(),
		};
		let proofs = records.iter().map(|facts| {
			let proof = |reads| Judge { facts, evidence: &evidence, reads }.proof();
			(facts.record, HeadProofs { finalized: proof(&finalized), best: proof(&best) })
		});
		Ok(Box::new(ProvenRecords(proofs.collect())))
	}
}

/// What each head proves about one transaction.
struct HeadProofs {
	finalized: Proof,
	best: Proof,
}

/// The answers of one pass, by record.
struct ProvenRecords(HashMap<DurableTxId, HeadProofs>);

impl ProvenRecords {
	fn proof(&self, tx: &DurableTxEntry, head: HeadKind) -> Option<Proof> {
		let proofs = self.0.get(&tx.id)?;
		Some(match head {
			HeadKind::Finalized => proofs.finalized,
			HeadKind::Best => proofs.best,
		})
	}
}

impl PassScope for ProvenRecords {
	fn proven_completed(&self, tx: &DurableTxEntry, head: HeadKind) -> bool {
		self.proof(tx, head).is_some_and(|proof| proof.completed)
	}

	fn proven_not_completed(&self, tx: &DurableTxEntry, head: HeadKind) -> bool {
		self.proof(tx, head).is_some_and(|proof| proof.not_completed)
	}
}

/// The transactions that created an input of `records` for good. Each one succeeded
/// finally, and its validity window is closed at the block `finalized`. One whose window
/// cannot be read is left out.
async fn read_settled_mints(
	deps: &CoinageDeps,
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
	read_closed_transactions(&deps.store, mints, finalized).await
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
