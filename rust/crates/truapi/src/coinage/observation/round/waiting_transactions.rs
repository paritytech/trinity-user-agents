//! Which waiting transactions a round wakes.

use super::{AssetReads, ObservationRound};
use crate::{
	coinage::{
		Asset, ChainParams, Snapshot,
		input_state::{InputState, coin_input_state, entry_input_states},
		plugins::CoinageWaitTag,
		registration::coinage_domain,
	},
	durable::DurableTxStatus,
};

impl ObservationRound<'_> {
	/// Wakes each transaction that may wait for an input that `reads` show as usable. The
	/// durability layer then asks the submission policy about it at once, and not only at
	/// its next regular question.
	pub fn wake_waiting_transactions(&self, reads: &AssetReads) {
		for input in find_inputs_worth_waking(&self.view, reads, self.now, self.params) {
			let tag = CoinageWaitTag::Input(input);
			self.deps.engine.on_wait_tag(&coinage_domain(), &tag.into());
		}
	}
}

/// The inputs of waiting transactions that need no more waiting: those that can be spent,
/// and the peer coins of another coinage instance, whose claims end at once.
///
/// An input is named at each block until its transaction is built, not only when it
/// arrives. Otherwise a transaction that the policy decides from an older block at the same
/// moment would not be woken.
fn find_inputs_worth_waking(
	view: &Snapshot,
	reads: &AssetReads,
	now: u64,
	params: &ChainParams,
) -> Vec<Asset> {
	let entries = reads.shown_entries();
	let input_states = |inputs: &[Asset]| -> Vec<(Asset, InputState)> {
		if inputs.iter().any(Asset::is_entry) {
			let ring_page_size = params.config().ring_page_size;
			return entry_input_states(inputs, &entries, ring_page_size, now);
		}
		let state = |coin: &Asset| (*coin, coin_input_state(coin, reads.coin(coin), now));
		inputs.iter().map(state).collect()
	};
	let records = view.registrations().records();
	let waiting = records.filter(|facts| facts.state.status == DurableTxStatus::PendingSubmission);
	waiting
		.flat_map(|facts| input_states(&facts.assets.inputs))
		.filter(|(_, state)| matches!(state, InputState::Usable | InputState::OtherInstance))
		.map(|(input, _)| input)
		.collect()
}

#[cfg(test)]
mod tests;
