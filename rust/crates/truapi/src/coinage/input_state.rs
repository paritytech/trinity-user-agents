//! Whether the inputs of a waiting transaction can be spent now. C2 decides by
//! it, and F1 wakes the transactions that wait for an input.

use std::collections::HashMap;

use super::{
	Asset, ChainParams, Snapshot,
	ledger::{CoinRead, EntryRead, ReadOutcome, Subject},
};

/// Whether an input can be spent at the best block, ignoring that the
/// transaction itself holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputState {
	/// There and unlocked. It is used, however late.
	Usable,
	/// Locked, not in the ring's root yet, or not read. The transaction waits,
	/// also after its deadline.
	NotYet,
	/// No coin at the key, or an entry in no ring, onboarding, suspended or
	/// unloaded. The transaction waits, and ends once a read taken after its
	/// deadline says so.
	Absent,
	/// A peer's coin that the layer cannot use, because it is one of another
	/// coinage instance. The claim ends at once.
	OtherInstance,
}

/// The state of each input that `reads` show. An input without a read is
/// [`InputState::NotYet`].
pub fn judge_inputs(
	inputs: &[Asset],
	reads: &HashMap<Asset, ReadOutcome>,
	now: u64,
	params: &ChainParams,
) -> Vec<(Asset, InputState)> {
	let state = |input: &Asset| {
		let read = reads.get(input);
		(*input, read.map_or(InputState::NotYet, |read| input_state(input, read, now, params)))
	};
	inputs.iter().map(state).collect()
}

/// The state that `read` gives `input`.
fn input_state(input: &Asset, read: &ReadOutcome, now: u64, params: &ChainParams) -> InputState {
	match read {
		ReadOutcome::Coin(CoinRead::Present(coin)) => unlocked_state(coin.locked_until, now),
		ReadOutcome::Coin(CoinRead::OtherInstance) if matches!(input, Asset::PeerCoin(_)) => {
			InputState::OtherInstance
		},
		ReadOutcome::Coin(CoinRead::Absent | CoinRead::OtherInstance) => InputState::Absent,
		ReadOutcome::Entry(entry) => entry_state(entry, now, params),
		ReadOutcome::Failed | ReadOutcome::Token { .. } | ReadOutcome::UnloadAllowance(_) => {
			InputState::NotYet
		},
	}
}

/// The state that `read` gives an entry.
fn entry_state(read: &EntryRead, now: u64, params: &ChainParams) -> InputState {
	match read {
		EntryRead::Included(entry) if entry.key_included(params.config().ring_page_size) => {
			unlocked_state(entry.locked_until, now)
		},
		EntryRead::Included(_) => InputState::NotYet,
		EntryRead::Absent |
		EntryRead::Onboarding |
		EntryRead::Suspended |
		EntryRead::Unloaded(_) => InputState::Absent,
	}
}

/// The state of an input that is there, locked until `locked_until`.
fn unlocked_state(locked_until: Option<u64>, now: u64) -> InputState {
	if locked_until.is_none_or(|until| until <= now) {
		InputState::Usable
	} else {
		InputState::NotYet
	}
}

/// What F1 last stored for each of `inputs`.
pub fn stored_reads(inputs: &[Asset], view: &Snapshot) -> HashMap<Asset, ReadOutcome> {
	let stored = |input: &Asset| {
		let observation = view.observation(&Subject::Asset(*input))?;
		Some((*input, observation.value.clone()?))
	};
	inputs.iter().filter_map(stored).collect()
}
