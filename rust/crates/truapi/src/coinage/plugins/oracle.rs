//! The completion oracle of the `coinage` domain: whether a sent transaction took effect.
//!
//! The durability layer looks for a sent transaction in the blocks of its validity
//! window. This oracle can answer without the block, from the coins and entries that the
//! chain shows. [`Judge`] holds the rules. They claim something only when the chain shows
//! it, so a read that failed proves nothing.

mod evidence;
mod head_reads;
mod judge;

use std::{collections::HashMap, sync::Arc};

use self::{
	evidence::StoredEvidence,
	head_reads::HeadReads,
	judge::{Judge, Proof},
};
use super::CoinageDeps;
use crate::{
	chain::Heads,
	chain_runtime::RuntimeFailure,
	coinage::{assembly::AssetKeys, asset_reader::AssetReader, ledger, registration::RecordFacts},
	durable::{CompletionOracle, DurableTxEntry, DurableTxId, HeadKind, PassScope},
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
		let finalized = HeadReads::read(&reader_at(heads.finalized.hash), &records, &view).await;
		let best = HeadReads::read(&reader_at(heads.best.hash), &records, &view).await;
		let evidence = StoredEvidence::collect(deps, &view, transactions, &records, heads).await;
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
