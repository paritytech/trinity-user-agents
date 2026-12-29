//! What happens to a waiting transaction when not all of its inputs can be spent.

use super::{
	WaitLimit,
	decision::{Decision, EndReason},
};
use crate::coinage::{Asset, input_state::InputState, plugins::CoinageWaitTag};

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
