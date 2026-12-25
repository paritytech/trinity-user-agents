//! [`Sweeps`]: starts the rescues and recyclings that are due.

use std::collections::BTreeSet;

use parity_scale_codec::Encode;

use super::{
	recycling::find_due_recyclings,
	rescue::{DueRescue, find_due_rescues},
};
use crate::{
	coinage::{
		PurseId, Snapshot, ledger,
		operation::{OpKey, OpKind, Retry},
		planning::{Destination, PlanInput},
		selection::Selection,
		start::{NewOperation, Request, StartContext, StartError, begin_and_start},
		tokens::count_tokens_for_new_operation,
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

	/// Starts the rescues that are due in `view` and have a free token, the ring that
	/// ends first at the beginning. The others wait for the next token period.
	///
	/// Returns the purses with a rescue that could not start for another reason, or
	/// whose tokens are not known yet.
	pub async fn start_rescues(&mut self, view: &Snapshot) -> Result<BTreeSet<PurseId>, DbError> {
		let params = self.context.params;
		let rescues = find_due_rescues(view, self.now, params);
		if view.unload_allowance().is_none() {
			return Ok(rescues.into_iter().map(|rescue| rescue.purse).collect());
		}
		let free_tokens = count_tokens_for_new_operation(self.now, view, params) as usize;
		let mut not_started = BTreeSet::new();
		for rescue in rescues.into_iter().take(free_tokens) {
			let purse = rescue.purse;
			if !self.start_rescue(rescue).await? {
				not_started.insert(purse);
			}
		}
		Ok(not_started)
	}

	/// Starts `rescue`, and returns whether it started.
	async fn start_rescue(&mut self, rescue: DueRescue) -> Result<bool, DbError> {
		let DueRescue { purse, unload, ring_expires_at } = rescue;
		let rescued = NewOperation { kind: OpKind::Rescue, arguments: unload.entries.encode() };
		let selection = Selection {
			purse,
			inputs: unload.entries,
			splits: Vec::new(),
			outputs: unload.delivered,
		};
		let input = PlanInput::Spend { selection, to: Destination::Purse(purse) };
		self.start_own_operation(rescued, Retry::UntilDispatched(ring_expires_at), input)
			.await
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
