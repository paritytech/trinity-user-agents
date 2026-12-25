//! Which waiting transactions a round wakes.

use std::collections::HashMap;

use super::round::Round;
use crate::{
	coinage::{
		Asset, ChainParams, Snapshot,
		input_state::{InputState, judge_inputs},
		ledger::ReadOutcome,
		plugins::CoinageWaitTag,
		registration::coinage_domain,
	},
	durable::DurableTxStatus,
};

impl Round<'_> {
	/// Tells the durability layer about each input that a transaction may be waiting
	/// for and that needs no more waiting by `reads`. It then asks C2 about that
	/// transaction at once.
	pub fn fire_wait_tags(&self, reads: &HashMap<Asset, ReadOutcome>) {
		if self.is_node_behind {
			return;
		}
		for input in find_arrived_inputs(&self.view, reads, self.now, self.params) {
			let tag = CoinageWaitTag::Input(input);
			self.deps.engine.on_wait_tag(&coinage_domain(), &tag.into());
		}
	}
}

/// The inputs of waiting transactions that can be spent now, and the peer coins
/// that belong to another coinage instance, whose claims end at once.
///
/// An input is named at each block until its transaction is built, not only when
/// it arrives. Otherwise a transaction that C2 decides from an older block at the
/// same moment would miss its tag.
pub fn find_arrived_inputs(
	view: &Snapshot,
	reads: &HashMap<Asset, ReadOutcome>,
	now: u64,
	params: &ChainParams,
) -> Vec<Asset> {
	let records = view.registrations().records();
	let waiting = records.filter(|facts| facts.state.status == DurableTxStatus::PendingSubmission);
	let inputs: Vec<Asset> = waiting.flat_map(|facts| &facts.assets.inputs).copied().collect();
	judge_inputs(&inputs, reads, now, params)
		.into_iter()
		.filter(|(_, state)| matches!(state, InputState::Usable | InputState::OtherInstance))
		.map(|(input, _)| input)
		.collect()
}
