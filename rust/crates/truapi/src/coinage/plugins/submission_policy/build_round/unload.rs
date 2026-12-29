//! The decision about a waiting unload. It spends entries of one ring, and needs a free
//! token on top.

use std::collections::HashMap;

use super::{
	BuildRound, WaitLimit,
	decision::{Decision, EndReason},
	inputs::{InputState, decide_unusable_inputs, entry_input_state},
	planned::PlannedUnload,
};
use crate::coinage::{
	Asset,
	assembly::Transaction,
	chain::RecyclerRing,
	classification::is_left_to_rescue,
	ledger::{AssetRecord, EntryRead},
	operation::OpKind,
	plugins::CoinageWaitTag,
	record_params::RecordParams,
	registration::RecordFacts,
};

/// What the chain shows for the entries of an unload. An entry that could not be read has no
/// item in the map.
type EntryReads = HashMap<Asset, EntryRead>;

impl BuildRound {
	/// What happens to the waiting unload `facts`. It is planned once all its entries can
	/// be spent and, for an export, the caller has committed it. Whether it is built then
	/// depends on the free tokens.
	pub async fn decide_unload(&self, facts: &RecordFacts, params: RecordParams) -> Decision {
		if self.has_entry_left_to_rescue(facts) {
			return Decision::End(EndReason::RingEndsSoon);
		}
		let entries = &facts.assets.inputs;
		let Some(first) = entries.first() else { return Decision::End(EndReason::NoInput) };
		let limit = self.find_wait_limit(params.retry(), facts);
		let reads = self.read_unload_entries(entries, limit).await;
		let states = self.entry_states(entries, &reads);
		if let Some(decision) = decide_unusable_inputs(&states, limit, self.proven_time) {
			return decision;
		}
		if self.awaits_commit(facts) {
			return Decision::wait_for(CoinageWaitTag::Commit(facts.operation.clone()));
		}
		let Some(ring) = self.find_ring(first, &reads) else {
			let finding = "an entry that can be spent is in no ring";
			return Decision::wait_after_contradiction(facts.record, finding);
		};
		let Some(outputs) = self.find_outputs(facts) else {
			let finding = "an output of an unload has no denomination";
			return Decision::wait_after_contradiction(facts.record, finding);
		};
		let retry = self.retry_for_attempt(params.retry(), facts);
		Decision::Unload(Box::new(PlannedUnload {
			record: facts.record,
			tx: Transaction { call: params.call(), inputs: entries.clone(), outputs },
			params: params.with_retry(retry),
			ring,
			wait_limit: limit,
		}))
	}

	/// The ring that `entry` is in. None when `reads` does not show it in one.
	fn find_ring(&self, entry: &Asset, reads: &EntryReads) -> Option<RecyclerRing> {
		let index = ring_index(reads.get(entry)?)?;
		let exponent = self.view.asset(entry)?.exponent;
		Some(RecyclerRing { exponent, index })
	}

	/// Whether the rescue sweep has to unload an entry of the waiting unload `facts`. Its
	/// ring ends soon, and this unload could hold the entry until then. The rescue itself
	/// is an unload too, and goes on.
	fn has_entry_left_to_rescue(&self, facts: &RecordFacts) -> bool {
		let operation = self.view.operation(&facts.operation);
		let is_rescue = operation.is_some_and(|operation| operation.kind == OpKind::Rescue);
		let entries = facts.assets.inputs.iter();
		let mut in_ring = entries.filter_map(|entry| self.view.entry_in_ring(entry));
		!is_rescue && in_ring.any(|entry| is_left_to_rescue(entry, self.now, self.params()))
	}

	/// What the chain shows for `entries`.
	///
	/// While the stored observations show that the unload has to wait, they are enough until
	/// the deadline. The best block is read now in two cases:
	///
	/// * after the deadline, because the observations can be from before the app was closed
	/// * before a build, because the chain looks at the alias of an entry only when it dispatches
	///   the unload, and a failed dispatch still uses up the free token
	async fn read_unload_entries(&self, entries: &[Asset], limit: WaitLimit) -> EntryReads {
		let stored = self.stored_entry_reads(entries);
		let states = self.entry_states(entries, &stored);
		let looks_spendable = states.iter().all(|(_, state)| *state == InputState::Usable);
		if !looks_spendable && !limit.has_passed(self.proven_time) {
			return stored;
		}
		let records: Vec<AssetRecord> =
			entries.iter().filter_map(|entry| self.view.asset(entry)).copied().collect();
		let found = self.best_block_reader().read_entries(&records).await;
		let read = |(asset, entry)| (asset, EntryRead::from_chain_data(entry, self.params()));
		found.into_iter().map(read).collect()
	}

	fn stored_entry_reads(&self, entries: &[Asset]) -> EntryReads {
		let read = |entry: &Asset| {
			let observation = self.view.entry_observation(entry)?.observation;
			Some((*entry, observation.value))
		};
		entries.iter().filter_map(read).collect()
	}

	/// The state of each of `entries`. The first one that is in a ring says which ring the
	/// unload is built in.
	fn entry_states(&self, entries: &[Asset], reads: &EntryReads) -> Vec<(Asset, InputState)> {
		let ring = entries.iter().find_map(|entry| ring_index(reads.get(entry)?));
		let page_size = self.params().config().ring_page_size;
		let state = |entry| entry_input_state(reads.get(entry), ring, page_size, self.now);
		entries.iter().map(|entry| (*entry, state(entry))).collect()
	}
}

/// The index of the ring that `entry` can be unloaded from, if it is in one.
fn ring_index(entry: &EntryRead) -> Option<u32> {
	match entry {
		EntryRead::Included(entry) => Some(entry.ring),
		EntryRead::Absent |
		EntryRead::Onboarding |
		EntryRead::Suspended |
		EntryRead::Unloaded(_) => None,
	}
}
