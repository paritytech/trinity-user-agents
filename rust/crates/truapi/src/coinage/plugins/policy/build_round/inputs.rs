//! Whether the inputs of a waiting transaction can be spent now, and what happens to the
//! transaction when they cannot.

use super::{
	WaitLimit,
	decision::{Decision, EndReason},
};
use crate::coinage::{
	Asset,
	ledger::{CoinRead, EntryRead},
	plugins::CoinageWaitTag,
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

/// The state of an entry of an unload, which the chain shows as `read`. `read` is none
/// when no read has returned. `ring` is the ring of the unload's first entry.
pub fn entry_input_state(
	read: Option<&EntryRead>,
	ring: Option<u32>,
	ring_page_size: u32,
	now: u64,
) -> InputState {
	match read {
		None => InputState::NotYet,
		Some(EntryRead::Included(entry)) if ring != Some(entry.ring) => InputState::OtherRing,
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

/// What happens to a transaction when not all of its `inputs` can be spent. None when they
/// can.
///
/// It ends when its deadline has passed and an input is missing. `inputs` have to come from
/// the best block then, whose time is `proven_time` or later (see
/// [`BuildRound`](super::BuildRound)).
pub fn decide_unusable_inputs(
	inputs: &[(Asset, InputState)],
	limit: WaitLimit,
	proven_time: u64,
) -> Option<Decision> {
	let any_is = |state: InputState| inputs.iter().any(|(_, input)| *input == state);
	if any_is(InputState::OtherInstance) {
		return Some(Decision::End(EndReason::OtherInstance));
	}
	let (unusable, _) = inputs.iter().find(|(_, state)| *state != InputState::Usable)?;
	if limit == WaitLimit::MintFailed {
		return Some(Decision::End(EndReason::MintFailed));
	}
	let is_missing = any_is(InputState::Missing) || any_is(InputState::OtherRing);
	if is_missing && limit.has_passed(proven_time) {
		return Some(Decision::End(EndReason::InputMissing));
	}
	Some(Decision::wait_for(CoinageWaitTag::Input(*unusable)))
}
