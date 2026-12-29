//! Whether the inputs of a waiting transaction can be spent now.
//!
//! The submission policy decides about a transaction by it, and the observation of a block
//! wakes the transactions whose input arrived.

use std::collections::HashMap;

use super::{
	Asset,
	ledger::{CoinRead, EntryRead},
};

/// Whether an input can be spent, ignoring that the waiting transaction itself holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputState {
	/// It is there and can be spent.
	Usable,
	/// It is there and locked, or its ring's root does not include it yet, or it could
	/// not be read. The transaction waits, also after its deadline.
	NotYet,
	/// There is no coin at the account. Or the entry is in no ring, waits to be put into
	/// one, is suspended or was unloaded.
	Missing,
	/// The entry is in another ring than the first entry of its unload. One unload proves
	/// all its entries in one ring, so it can never be built once they are apart.
	OtherRing,
	/// A peer's coin that belongs to another coinage instance.
	OtherInstance,
}

impl InputState {
	/// The state of an input that is there, locked until `locked_until`.
	fn from_lock(locked_until: Option<u64>, now: u64) -> Self {
		if locked_until.is_some_and(|until| until > now) { Self::NotYet } else { Self::Usable }
	}
}

/// The state of `coin`, which the chain shows as `read`. `read` is none when no read has
/// returned.
pub fn coin_input_state(coin: &Asset, read: Option<&CoinRead>, now: u64) -> InputState {
	match read {
		None => InputState::NotYet,
		Some(CoinRead::Present(on_chain)) => InputState::from_lock(on_chain.locked_until, now),
		Some(CoinRead::Absent) => InputState::Missing,
		// A claim can never use such a coin. An own coin that was expected at the account can
		// still come.
		Some(CoinRead::OtherInstance) => match coin {
			Asset::PeerCoin(_) => InputState::OtherInstance,
			Asset::Coin { .. } | Asset::Entry { .. } => InputState::Missing,
		},
	}
}

/// The state of each of the `entries` of one unload. An entry that is missing in `reads`
/// was not read. The first one that is in a ring says which ring the unload is built in.
pub fn entry_input_states(
	entries: &[Asset],
	reads: &HashMap<Asset, EntryRead>,
	ring_page_size: u32,
	now: u64,
) -> Vec<(Asset, InputState)> {
	let unload_ring = entries.iter().find_map(|entry| unloadable_ring_index(reads.get(entry)?));
	let state = |entry| entry_input_state(reads.get(entry), unload_ring, ring_page_size, now);
	entries.iter().map(|entry| (*entry, state(entry))).collect()
}

/// The state of an entry of an unload that is built in the ring `unload_ring`.
fn entry_input_state(
	read: Option<&EntryRead>,
	unload_ring: Option<u32>,
	ring_page_size: u32,
	now: u64,
) -> InputState {
	match read {
		None => InputState::NotYet,
		Some(EntryRead::Included(entry)) if unload_ring != Some(entry.ring) => {
			InputState::OtherRing
		},
		Some(EntryRead::Included(entry)) if entry.key_included(ring_page_size) => {
			InputState::from_lock(entry.locked_until, now)
		},
		Some(EntryRead::Included(_)) => InputState::NotYet,
		Some(
			EntryRead::Absent |
			EntryRead::Onboarding |
			EntryRead::Suspended |
			EntryRead::Unloaded(_),
		) => InputState::Missing,
	}
}

/// The index of the ring that `entry` can be unloaded from, if it is in one.
fn unloadable_ring_index(entry: &EntryRead) -> Option<u32> {
	match entry {
		EntryRead::Included(entry) => Some(entry.ring),
		EntryRead::Absent |
		EntryRead::Onboarding |
		EntryRead::Suspended |
		EntryRead::Unloaded(_) => None,
	}
}
