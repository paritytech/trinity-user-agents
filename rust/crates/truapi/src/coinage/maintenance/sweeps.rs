//! [`Sweeps`]: starts the rescues and recyclings that are due.

use parity_scale_codec::Encode;

use super::{
	recycling::find_due_recyclings,
	rescue::{DueRescue, find_due_rescues},
};
use crate::{
	coinage::{
		PurseId,
		classification::WalletFacts,
		ledger,
		operation::{OpKey, OpKind, Retry},
		planning::{Destination, PlanInput},
		selection::Selection,
		start::{NewOperation, StartContext, StartError, StartRequest, start_new_operation},
	},
	store::{Db, DbError},
};

/// Starts the layer's own operations that are due in one state of the wallet, and remembers
/// them.
pub struct Sweeps<'a> {
	context: &'a StartContext<'a>,
	store: &'a Db,
	facts: WalletFacts<'a>,
	started: Vec<OpKey>,
}

impl<'a> Sweeps<'a> {
	/// The sweeps over the wallet in the state `facts`.
	pub fn new(context: &'a StartContext<'a>, store: &'a Db, facts: WalletFacts<'a>) -> Self {
		Self { context, store, facts, started: Vec::new() }
	}

	/// The operations started so far.
	pub fn into_started(self) -> Vec<OpKey> {
		self.started
	}

	/// Starts the rescues that are due and have a free token, the ring that ends first at the
	/// beginning. The others wait for the next token period.
	///
	/// Returns the purses with a rescue that could not start for another reason. While
	/// nobody knows how many tokens are free, no rescue starts, and all of them are such
	/// purses.
	pub async fn start_rescues(&mut self) -> Result<Vec<PurseId>, DbError> {
		let rescues = find_due_rescues(self.facts);
		let Some(quota) = self.facts.quota else {
			return Ok(rescues.into_iter().map(|rescue| rescue.purse).collect());
		};
		let free_tokens = quota.count_tokens_for_new_operation(self.facts.view);
		let mut not_started = Vec::new();
		for rescue in rescues.into_iter().take(free_tokens) {
			let purse = rescue.purse;
			if !self.start_rescue(rescue).await? {
				not_started.push(purse);
			}
		}
		Ok(not_started)
	}

	/// Starts `rescue`, and returns whether it started.
	async fn start_rescue(&mut self, rescue: DueRescue) -> Result<bool, DbError> {
		let DueRescue { purse, unload, ring_expires_at } = rescue;
		let operation = NewOperation { kind: OpKind::Rescue, arguments: unload.entries.encode() };
		let selection = Selection::of_whole_assets(purse, unload.entries, unload.delivered);
		let input = PlanInput::Spend { selection, to: Destination::Purse(purse) };
		self.start_own_operation(operation, Retry::UntilDispatched(ring_expires_at), input)
			.await
	}

	/// Starts every recycling that is due, the oldest coin first. Each is retried for one
	/// token period.
	pub async fn start_recyclings(&mut self) -> Result<(), DbError> {
		let retry = Retry::Until(self.facts.now + self.facts.params.token_period().as_secs());
		for recycling in find_due_recyclings(self.facts) {
			let arguments = recycling.coin.encode();
			let operation = NewOperation { kind: OpKind::Recycle, arguments };
			let input = PlanInput::Recycle { coins: vec![recycling.coin], into: recycling.purse };
			self.start_own_operation(operation, retry, input).await?;
		}
		Ok(())
	}

	/// Starts one of the layer's own operations, and returns whether it started. A start is
	/// refused for example when another operation took an input first.
	async fn start_own_operation(
		&mut self,
		operation: NewOperation,
		retry: Retry,
		input: PlanInput,
	) -> Result<bool, DbError> {
		let key = OpKey::own(self.store.write(ledger::next_operation_id).await?);
		let (kind, request) = (operation.kind, StartRequest::InputsChosen(input));
		let now = self.facts.now;
		match start_new_operation(self.context, &key, operation, retry, request, now).await {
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
