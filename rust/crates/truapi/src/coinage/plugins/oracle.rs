//! The `coinage` domain's completion oracle: what the chain proves about sent
//! transactions (invariant 2).

mod asset_keys;
mod chain_reads;
mod judge;
mod token_guard;

use std::{
	collections::{HashMap, HashSet},
	sync::Arc,
};

use self::{
	asset_keys::ChainKeys,
	chain_reads::ChainReads,
	judge::{Judge, MintWindows, Proof},
	token_guard::read_token_guards,
};
use super::CoinageDeps;
use crate::{
	chain::Heads,
	chain_runtime::RuntimeFailure,
	coinage::{Snapshot, assembly::AssetKeys, ledger, registration::RecordFacts},
	durable::{self, CompletionOracle, DurableTxEntry, DurableTxId, HeadKind, PassScope},
	runtime::load_vrf,
	store::Db,
};

/// Proves transactions of the layer completed or not completed.
pub struct CoinageOracle(Arc<CoinageDeps>);

impl CoinageOracle {
	/// An oracle over `deps`.
	pub fn new(deps: Arc<CoinageDeps>) -> Self {
		Self(deps)
	}

	/// The keys of the layer's own assets. Fails while the seed is unavailable.
	async fn asset_keys(&self) -> Result<AssetKeys, RuntimeFailure> {
		let entropy = self.0.seed.entropy();
		let entropy = entropy.ok_or_else(|| pass_failure("the seed is unavailable"))?;
		let vrf = load_vrf().await.map_err(pass_failure)?;
		Ok(AssetKeys::new(entropy, vrf))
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
		let (deps, now) = (&self.0, (self.0.clock)());
		let view = deps.store.read(ledger::snapshot).await.map_err(pass_failure)?;
		let asset_keys = self.asset_keys().await?;
		let records: Vec<&RecordFacts> = transactions
			.iter()
			.filter_map(|entry| view.registrations().record(entry.id))
			.collect();
		let windows = read_mint_windows(&deps.store, &records, &view).await;
		let keys = ChainKeys::derive(&records, &view, &asset_keys);
		let evidence = PassEvidence {
			view: &view,
			finalized: ChainReads::read_at_block(&*deps.people, heads.finalized.hash, &keys).await,
			best: ChainReads::read_at_block(&*deps.people, heads.best.hash, &keys).await,
			token_guards: read_token_guards(deps, &records, now, heads.finalized.hash).await,
			keys,
			mint_windows: MintWindows { windows, finalized: heads.finalized.number },
			now,
		};
		let proofs = records.iter().map(|facts| (facts.record, evidence.judge(facts)));
		Ok(Box::new(ProvenRecords(proofs.collect())))
	}
}

/// What a pass read from the store and at both heads.
struct PassEvidence<'a> {
	view: &'a Snapshot,
	keys: ChainKeys,
	finalized: ChainReads,
	best: ChainReads,
	/// Whether the unload token of a record rules a failed dispatch out, for the
	/// records that unload.
	token_guards: HashMap<DurableTxId, bool>,
	mint_windows: MintWindows,
	now: u64,
}

impl PassEvidence<'_> {
	/// What both heads prove about the record `facts`.
	fn judge(&self, facts: &RecordFacts) -> HeadProofs {
		let token_guard = self.token_guards.get(&facts.record).copied().unwrap_or(true);
		let proof = |reads| {
			let (view, keys, mint_windows) = (self.view, &self.keys, &self.mint_windows);
			Judge { facts, view, keys, reads, now: self.now, mint_windows }.proof(token_guard)
		};
		HeadProofs { finalized: proof(&self.finalized), best: proof(&self.best) }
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

/// The window of each record that finally minted an input of `records`. A
/// window that cannot be read is left out, so its input is not settled.
async fn read_mint_windows(
	store: &Db,
	records: &[&RecordFacts],
	view: &Snapshot,
) -> HashMap<DurableTxId, durable::Window> {
	let inputs = records.iter().flat_map(|facts| &facts.assets.inputs);
	let mints: HashSet<DurableTxId> = inputs
		.filter_map(|input| view.registrations().creator(input))
		.filter(|mint| mint.has_finally_succeeded())
		.map(|mint| mint.record)
		.collect();
	let read = store.read(move |conn| {
		let window = |mint| Some((mint, durable::entry(conn, mint).ok()??.window));
		Ok(mints.into_iter().filter_map(window).collect())
	});
	read.await.unwrap_or_default()
}
