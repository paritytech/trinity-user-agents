//! The recovery loop: passes on every wake and every head of a chain with
//! live transactions, until nothing is live.

use core::ops::ControlFlow;
use std::{
	borrow::Cow,
	collections::{BTreeMap, BTreeSet},
	sync::Arc,
};

use futures::{
	FutureExt,
	future::ready,
	stream::{self, BoxStream, SelectAll, StreamExt},
};
use rusqlite::Connection;
use subxt::utils::H256;
use tracing::warn;

use super::DurableTxEngine;
use crate::{
	chain::HeadEvent,
	chain_runtime::RuntimeFailure,
	durable::{dao, model::DomainId},
	store::DbError,
};

/// What wakes the loop.
enum Trigger {
	/// Something may have changed: run another pass.
	Pass,
	/// A new block of the chain with `genesis`.
	Head { genesis: H256 },
	/// The loop can no longer follow the new blocks of the chain with
	/// `genesis`.
	HeadsLost { genesis: H256, reason: String },
}

type TriggerStream = BoxStream<'static, Trigger>;

/// The sources of triggers: wakes, the rows waiting to be built, and the
/// new blocks of each followed chain.
struct Triggers {
	streams: SelectAll<TriggerStream>,
	/// Chains whose new blocks the loop follows, each from the first pass
	/// that finds live transactions on it.
	followed: BTreeSet<H256>,
}

/// Chains whose new blocks the loop can no longer follow, with the reason.
#[derive(Default)]
struct LostChains(BTreeMap<H256, String>);

impl LostChains {
	fn contains(&self, genesis: H256) -> bool {
		self.0.contains_key(&genesis)
	}

	/// Whether recovery lost the heads of every chain in `chains`.
	fn contains_all(&self, chains: &BTreeSet<H256>) -> bool {
		chains.iter().all(|genesis| self.contains(*genesis))
	}

	/// The [`RecoveryError::HeadsLost`] of the first lost chain in
	/// `live_chains`, or `None` when no lost chain has live transactions.
	fn heads_lost_error(&self, live_chains: &BTreeSet<H256>) -> Option<RecoveryError> {
		let (genesis, reason) = self.0.iter().find(|(genesis, _)| live_chains.contains(genesis))?;
		Some(RecoveryError::HeadsLost { genesis: *genesis, reason: reason.clone() })
	}
}

/// Why recovery stopped while transactions were still live. The host retries.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum RecoveryError {
	/// The runtime has no core database, so there is nothing to recover.
	#[error("no core database configured")]
	NotConfigured,
	/// A chain's head subscription failed or ended while transactions on it
	/// were still pending, so nothing would drive their next pass.
	#[error("head events of chain {genesis:?} unavailable: {reason}")]
	HeadsLost {
		/// Genesis hash of the chain.
		genesis: H256,
		/// What happened.
		reason: String,
	},
}

impl DurableTxEngine {
	/// Runs recovery passes until no pending transaction is left whose outcome
	/// recovery can look up, and none waits to be built.
	///
	/// Recovery looks up a transaction's outcome on chain only when no sending
	/// task is following it and its domain has a registered oracle. It also
	/// starts building waiting transactions, since after a restart nothing
	/// else does.
	///
	/// The first pass runs as soon as this is called. After that, a pass runs on
	/// each new block of a chain with live transactions at the last pass,
	/// whenever a sending task stops following a transaction, and whenever
	/// the last transaction waiting to be built stops waiting. Recovery
	/// follows a chain's new blocks only once it finds live transactions on
	/// it. Anything that arrives while a pass runs is handled by the next pass.
	///
	/// If the ledger cannot be read, recovery keeps running. When it can no
	/// longer follow a chain's new blocks, it keeps serving the other chains,
	/// then fails with [`RecoveryError::HeadsLost`] if that chain still has
	/// pending transactions. Failing or being dropped leaves every pending
	/// transaction in the ledger for the next run.
	pub async fn run_until_settled(self: &Arc<Self>) -> Result<(), RecoveryError> {
		let mut triggers = Triggers {
			streams: stream::select_all([
				self.recovery_wakes.subscribe().map(|()| Trigger::Pass).boxed(),
				self.built_triggers().await,
			]),
			followed: BTreeSet::new(),
		};
		let mut lost = LostChains::default();
		loop {
			self.run_pass().await;
			let live_chains = match self.after_pass(&lost).await {
				ControlFlow::Break(ended) => return ended,
				ControlFlow::Continue(live_chains) => live_chains,
			};
			self.follow_heads(&mut triggers, live_chains.as_ref());
			wait_for_pass(&mut triggers, &mut lost, live_chains.as_ref()).await;
		}
	}

	/// Follows the new blocks of each chain in `live_chains`, or of every
	/// registered chain while those are unknown. A chain stays followed
	/// until recovery ends, and each chain's subscription opens on its own.
	fn follow_heads(self: &Arc<Self>, triggers: &mut Triggers, live_chains: Option<&BTreeSet<H256>>) {
		let chains = live_chains.map_or_else(|| Cow::Owned(self.registry.chains()), Cow::Borrowed);
		for &genesis in chains.iter() {
			if triggers.followed.insert(genesis) {
				let engine = self.clone();
				let heads = async move { engine.head_triggers(genesis).await };
				triggers.streams.push(stream::once(heads).flatten().boxed());
			}
		}
	}

	/// One trigger each time the last row waiting to be built stops
	/// waiting, from now on. Building follows no chain's heads, so a row
	/// given up after they were lost would otherwise end recovery's work
	/// with no pass left to notice.
	async fn built_triggers(&self) -> TriggerStream {
		let registry = self.registry.clone();
		let mut waiting = dao::observe_waiting_domains(&self.db)
			.map(move |domains| domains.map(|domains| registry.serves_any(&domains)));
		waiting.next().await;
		waiting.filter_map(|waiting| ready(as_built_trigger(waiting))).boxed()
	}

	/// One trigger per head of the chain with `genesis`, ending in
	/// [`Trigger::HeadsLost`] when the node's head subscription cannot open
	/// or ends.
	async fn head_triggers(&self, genesis: H256) -> TriggerStream {
		let heads = match self.heads.head_events(genesis).await {
			Ok(heads) => heads,
			Err(error) => return heads_lost(genesis, error.to_string()),
		};
		heads
			.filter_map(move |head| ready(as_trigger(genesis, head)))
			.chain(heads_lost(genesis, "head events ended".into()))
			.boxed()
	}

	/// Whether recovery goes on after a pass, with the chains that have live
	/// transactions, or `None` when the ledger cannot be read. It goes on
	/// while a transaction some registered domain can decide is live on a
	/// chain whose heads it still receives. Rows of an unregistered domain do
	/// not count: no pass could decide them. Once no such chain is left, it
	/// fails if a chain whose heads were lost still has live transactions,
	/// and otherwise goes on only while a transaction waits to be built.
	async fn after_pass(
		&self,
		lost: &LostChains,
	) -> ControlFlow<Result<(), RecoveryError>, Option<BTreeSet<H256>>> {
		let Some(live_chains) = self.readable_live_chains().await else {
			return ControlFlow::Continue(None);
		};
		if lost.contains_all(&live_chains) {
			if let Some(error) = lost.heads_lost_error(&live_chains) {
				return ControlFlow::Break(Err(error));
			}
			if !self.waits_to_be_built().await {
				return ControlFlow::Break(Ok(()));
			}
		}
		ControlFlow::Continue(Some(live_chains))
	}

	/// The chains with live transactions, or `None` when the ledger cannot
	/// be read.
	async fn readable_live_chains(&self) -> Option<BTreeSet<H256>> {
		let domains = self.read_or_warn(dao::live_domains).await?;
		Some(self.chains_of(&domains))
	}

	/// Whether a transaction of a registered domain waits to be built. An unreadable ledger counts
	/// as one waiting.
	async fn waits_to_be_built(&self) -> bool {
		let waiting = self.read_or_warn(dao::waiting_domains).await;
		waiting.is_none_or(|domains| self.registry.serves_any(&domains))
	}

	/// The result of `query`, or `None` when the ledger cannot be read.
	/// An unreadable ledger keeps recovery running: abandoning transactions
	/// is far worse than one more pass.
	async fn read_or_warn<T: Send + 'static>(
		&self,
		query: fn(&Connection) -> Result<T, DbError>,
	) -> Option<T> {
		self.db
			.read(query)
			.await
			.inspect_err(|error| {
				warn!(%error, "durable recovery could not read the ledger");
			})
			.ok()
	}

	/// The chains `domains` live on, skipping unregistered domains.
	pub(super) fn chains_of(&self, domains: &[DomainId]) -> BTreeSet<H256> {
		domains.iter().filter_map(|domain| self.registry.chain(domain)).collect()
	}
}

/// A head read is one trigger. A failed read is one missed head, not a
/// reason to stop: later heads still follow.
fn as_trigger(genesis: H256, head: Result<HeadEvent, RuntimeFailure>) -> Option<Trigger> {
	match head {
		Ok(_) => Some(Trigger::Head { genesis }),
		Err(error) => {
			warn!(?genesis, %error, "durable recovery missed a head");
			None
		},
	}
}

/// A pass once nothing waits to be built. A failed read is skipped: the
/// ledger is observed again on the next commit.
fn as_built_trigger(waiting: Result<bool, DbError>) -> Option<Trigger> {
	match waiting {
		Ok(false) => Some(Trigger::Pass),
		Ok(true) | Err(_) => None,
	}
}

fn heads_lost(genesis: H256, reason: String) -> TriggerStream {
	stream::once(ready(Trigger::HeadsLost { genesis, reason })).boxed()
}

/// Waits for a trigger that makes a pass due, then takes every one already
/// queued behind it, so heads that arrived during a pass cost one more pass,
/// not one each.
async fn wait_for_pass(
	triggers: &mut Triggers,
	lost: &mut LostChains,
	live_chains: Option<&BTreeSet<H256>>,
) {
	while let Some(trigger) = triggers.streams.next().await {
		if record(trigger, lost, live_chains) {
			break;
		}
	}
	while let Some(Some(trigger)) = triggers.streams.next().now_or_never() {
		record(trigger, lost, live_chains);
	}
}

/// Records a lost chain in `lost`, and returns whether `trigger` makes a pass
/// due. A new block makes one due only on a chain in `live_chains`, or on any
/// chain while those are unknown: a row that goes live later wakes recovery
/// once its sending task stops following it.
fn record(trigger: Trigger, lost: &mut LostChains, live_chains: Option<&BTreeSet<H256>>) -> bool {
	match trigger {
		Trigger::Pass => true,
		Trigger::Head { genesis } => live_chains.is_none_or(|live| live.contains(&genesis)),
		Trigger::HeadsLost { genesis, reason } => {
			warn!(?genesis, %reason, "durable recovery lost a chain's heads");
			lost.0.insert(genesis, reason);
			true
		},
	}
}

#[cfg(test)]
mod tests;
