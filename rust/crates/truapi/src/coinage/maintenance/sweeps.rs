//! [`Sweeps`]: starts the rescues and recyclings that are due.

use std::collections::BTreeSet;

use parity_scale_codec::Encode;

use super::{recycling::find_due_recyclings, rescue::find_due_rescues};
use crate::{
	coinage::{
		PurseId, Snapshot, ledger,
		operation::{OpKey, OpKind, Retry},
		planning::{Destination, PlanInput},
		selection::Selection,
		start::{NewOperation, Request, StartContext, StartError, begin_and_start},
	},
	store::{Db, DbError},
};

/// Starts the layer's own operations at one instant, and remembers them.
pub struct Sweeps<'a> {
	context: &'a StartContext<'a>,
	store: &'a Db,
	now: u64,
	started: Vec<OpKey>,
}

impl<'a> Sweeps<'a> {
	/// The sweeps at `now`.
	pub fn new(context: &'a StartContext<'a>, store: &'a Db, now: u64) -> Self {
		Self { context, store, now, started: Vec::new() }
	}

	/// The operations started so far.
	pub fn into_started(self) -> Vec<OpKey> {
		self.started
	}

	/// Starts every rescue that is due in `view`, the ring that ends first at the
	/// beginning. Returns the purses with a rescue that could not start.
	pub async fn start_rescues(&mut self, view: &Snapshot) -> Result<BTreeSet<PurseId>, DbError> {
		let mut not_started = BTreeSet::new();
		for rescue in find_due_rescues(view, self.now, self.context.params) {
			let (purse, unload) = (rescue.purse, rescue.unload);
			let rescued = NewOperation { kind: OpKind::Rescue, arguments: unload.entries.encode() };
			let selection = Selection {
				purse,
				inputs: unload.entries,
				splits: Vec::new(),
				outputs: unload.delivered,
			};
			let input = PlanInput::Spend { selection, to: Destination::Purse(purse) };
			let retry = Retry::UntilDispatched(rescue.ring_expires_at);
			if !self.start_own_operation(rescued, retry, input).await? {
				not_started.insert(purse);
			}
		}
		Ok(not_started)
	}

	/// Starts every recycling that is due in `view`, the oldest coin first.
	pub async fn start_recyclings(&mut self, view: &Snapshot) -> Result<(), DbError> {
		let retry = Retry::Until(self.now + self.context.params.token_period().as_secs());
		for recycling in find_due_recyclings(view, self.now, self.context.params) {
			let recycled =
				NewOperation { kind: OpKind::Recycle, arguments: recycling.coin.encode() };
			let input = PlanInput::Recycle { coins: vec![recycling.coin], into: recycling.purse };
			self.start_own_operation(recycled, retry, input).await?;
		}
		Ok(())
	}

	/// Starts one of the layer's own operations, and returns whether it started. A
	/// start is refused when no token is free, and when another operation took an
	/// input first.
	async fn start_own_operation(
		&mut self,
		operation: NewOperation,
		retry: Retry,
		input: PlanInput,
	) -> Result<bool, DbError> {
		let key = OpKey::own(self.store.write(ledger::next_operation_id).await?);
		let (kind, request) = (operation.kind, Request::Given(input));
		match begin_and_start(self.context, &key, operation, retry, request, self.now).await {
			Ok(_) => {
				self.started.push(key);
				Ok(true)
			},
			Err(StartError::Db(error)) => Err(error),
			Err(refusal) => {
				tracing::debug!(?kind, %refusal, "a coinage sweep did not start");
				Ok(false)
			},
		}
	}
}
