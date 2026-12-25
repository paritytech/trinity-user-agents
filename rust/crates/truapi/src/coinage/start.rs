//! E3 · Operation start: an operation from request to registration.
//!
//! Selection, the token count and planning run in the plan callback, inside
//! the registration's store transaction, so selection reads exactly the
//! state the registration commits against (invariant 1). The registration
//! callback then writes C1's rows with the records' identities. Nothing is
//! built here: C2's rebuild policy builds every attempt later.

mod prepare;
mod refusal;

pub use refusal::StartError;

use std::sync::{Arc, Mutex};

use rusqlite::Transaction;

use self::{
	prepare::{Prepared, prepare, select_request},
	refusal::Refusal,
};
use super::{
	Asset, ChainParams, CoinSecret, Exponent, HeldBackSpend, Initiator, PurseId, Snapshot,
	namespace::coin_key,
	operation::{self, Begun, OpKey, OpKind, Retry},
	planning::{Destination, PlanInput},
	policy::effective,
	registration::{coinage_domain, registry_domain},
	selection::{SelectError, SelectRequest, select},
};
use crate::durable::{DomainId, DurableRequest, DurableTxEngine, DurableTxId};

/// What to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
	/// B3 chooses the inputs.
	Select {
		/// The purse, already resolved.
		from: PurseId,
		/// How many cents.
		amount: u64,
		/// Where they go.
		to: Destination,
		/// Who asked, for held-back spending; none for a rebalance.
		initiator: Option<Initiator>,
		/// The user confirmed spending held-back value.
		confirmed: bool,
	},
	/// The caller chose: a sweep, an offload phase, a claim, a load, the
	/// registry.
	Given(PlanInput),
}

/// A coin an export hands to its payee.
#[derive(Clone, Debug, PartialEq, Eq)]
#[derive(uniffi::Record)]
pub struct ExportedCoin {
	/// The coin's account.
	pub account: [u8; 32],
	/// The secret controlling it.
	pub secret: CoinSecret,
	/// Its denomination.
	pub exponent: Exponent,
}

/// A started operation's records, and for an export its coins.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registered {
	/// The records, in plan order.
	pub records: Vec<DurableTxId>,
	/// For an export, the coins handed to the payee.
	pub exported: Vec<ExportedCoin>,
}

/// What starting an operation runs on.
pub struct Launcher<'a> {
	/// The durability layer the records are registered with.
	pub engine: &'a Arc<DurableTxEngine>,
	/// The parameters of the last runtime check that passed.
	pub params: &'a ChainParams,
	/// The recovery phrase's entropy, which derives an export's coin keys.
	pub entropy: &'a [u8],
}

/// A new operation, recorded in B4 in the same store transaction that
/// registers its records.
pub struct Begin {
	/// What it does.
	pub kind: OpKind,
	/// The SCALE encoding of the arguments it was started with.
	pub arguments: Vec<u8>,
}

/// What [`begin_and_start`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launched {
	/// The key was new: the operation is recorded and its records registered.
	New(Registered),
	/// The key names an operation with the same kind and arguments; nothing
	/// was written.
	Existing,
}

/// Starts `request` as a further step of the operation `key`, which is
/// already recorded, whose records retry by `retry`.
pub async fn start(
	launcher: &Launcher<'_>,
	key: &OpKey,
	retry: Retry,
	request: Request,
	now: u64,
) -> Result<Registered, StartError> {
	let params = launcher.params.clone();
	let step = Step { key: key.clone(), begin: None, retry, request, now, params };
	match launch(launcher, step).await? {
		Launched::New(registered) => Ok(registered),
		// Only a start that begins the operation can find it existing.
		Launched::Existing => Err(StartError::Nothing),
	}
}

/// Records the operation `key` and starts `request` as it, in one store
/// transaction, so a start that is refused records no operation; finds the
/// operation instead when `key` already names it (B4 `begin`).
pub async fn begin_and_start(
	launcher: &Launcher<'_>,
	key: &OpKey,
	begin: Begin,
	retry: Retry,
	request: Request,
	now: u64,
) -> Result<Launched, StartError> {
	let params = launcher.params.clone();
	let step = Step { key: key.clone(), begin: Some(begin), retry, request, now, params };
	launch(launcher, step).await
}

/// What one start does, on its own so that the plan callback can own it.
struct Step {
	key: OpKey,
	/// Set when the start also records the operation.
	begin: Option<Begin>,
	retry: Retry,
	request: Request,
	now: u64,
	params: ChainParams,
}

impl Step {
	/// The plan callback: records a new operation, then prepares the step.
	fn plan(&self, tx: &Transaction<'_>) -> Result<Prepared, Refusal> {
		if let Some(begin) = &self.begin {
			begin_operation(tx, &self.key, begin)?;
		}
		prepare(tx, &self.key, &self.request, self.now, &self.params)
	}
}

async fn launch(launcher: &Launcher<'_>, step: Step) -> Result<Launched, StartError> {
	let (domain, key) = (serving_domain(&step.request), step.key.clone());
	let prepared: Arc<Mutex<Option<Prepared>>> = Arc::default();
	let planned = prepared.clone();
	let request = DurableRequest::deferred_in(domain.clone(), Some(key.group()), move |tx| {
		let ready = step.plan(tx)?;
		let submissions = ready.submissions(step.retry);
		*planned.lock().expect("no holder of the plan panics") = Some(ready);
		Ok(submissions)
	});
	let registered = launcher.engine.execute_with(request, move |tx, ids| {
		let ready = prepared.lock().expect("no holder of the plan panics").take();
		ready.ok_or(Refusal::Nothing)?.register(tx, &domain, &key, ids)
	});
	match registered.await.map_err(Refusal::from) {
		Ok((records, coins)) => {
			let exported = exported_coins(launcher.entropy, &coins);
			Ok(Launched::New(Registered { records, exported }))
		},
		Err(refusal) => refusal.into_launched(),
	}
}

/// The domain that serves the transactions of `request`.
fn serving_domain(request: &Request) -> DomainId {
	match request {
		Request::Given(PlanInput::RegisterInstallation(_)) => registry_domain(),
		Request::Given(_) | Request::Select { .. } => coinage_domain(),
	}
}

/// Records the new operation `key`, or refuses when the key is known.
fn begin_operation(tx: &Transaction<'_>, key: &OpKey, begin: &Begin) -> Result<(), Refusal> {
	match operation::begin(tx, key, begin.kind, &begin.arguments)? {
		Ok(Begun::New) => Ok(()),
		Ok(Begun::Existing) => Err(Refusal::Existing),
		Err(_) => Err(Refusal::KeyReused),
	}
}

/// Whether `request` needs the user's confirmation before it starts: its
/// initiator's setting is `AfterConfirmation`, it is not confirmed, and only
/// held-back value covers it (A4).
pub fn needs_confirmation(
	view: &Snapshot,
	request: &Request,
	now: u64,
	params: &ChainParams,
) -> bool {
	let Request::Select { from, amount, initiator: Some(initiator), confirmed: false, .. } =
		request
	else {
		return false;
	};
	let policy = effective(view.policy(), params);
	if policy.held_back_for(*initiator) != HeldBackSpend::AfterConfirmation {
		return false;
	}
	let ready_only = select_request(*from, *amount, Some(*initiator));
	let with_held_back = SelectRequest { held_back: true, ..ready_only };
	let ready_selection = select(view, ready_only, now, params);
	matches!(ready_selection, Err(SelectError::InsufficientFunds { .. })) &&
		select(view, with_held_back, now, params).is_ok()
}

/// The secrets of an export's coins, derived from the seed.
pub fn exported_coins(entropy: &[u8], coins: &[(Asset, Exponent)]) -> Vec<ExportedCoin> {
	coins
		.iter()
		.filter_map(|(coin, exponent)| {
			let Asset::Coin { purse, installation, index } = coin else { return None };
			let (secret, account) = coin_key(entropy, *purse, *installation, *index).ok()?;
			Some(ExportedCoin { account, secret, exponent: *exponent })
		})
		.collect()
}

#[cfg(test)]
mod tests;
