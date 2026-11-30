use super::*;

const AT: u64 = 1_800_000_000;

/// The first resends follow the replaced keys' `Disconnected` within seconds,
/// so a burst of them is answered; past it, one more per refill interval.
#[test]
fn resends_of_the_same_change_are_answered_in_a_burst_then_at_the_refill_rate() {
	let mut answers = ReplacedKeyAnswers::default();
	let mut answer = |at| answers.answer("rotate-1", true, at).is_some();

	assert_eq!(
		[
			answer(AT),
			answer(AT + 1),
			answer(AT + 2),
			answer(AT + 3),
			answer(AT + 4),
			answer(AT + SAME_CHANGE_RESEND_REFILL_SECS - 1),
			answer(AT + SAME_CHANGE_RESEND_REFILL_SECS),
			answer(AT + SAME_CHANGE_RESEND_REFILL_SECS + 1),
		],
		[true, true, true, true, false, false, true, false]
	);
}

/// A copy asking for its own change is told once per request, and only so many
/// times, while the same change still gets its answer.
#[test]
fn other_changes_are_refused_once_each_and_only_so_many_times() {
	let mut answers = ReplacedKeyAnswers::default();
	let first = answers.answer("copy-0", false, AT);
	let again = answers.answer("copy-0", false, AT);
	for copy in 1..MAX_REFUSED_CHANGES {
		answers.answer(&format!("copy-{copy}"), false, AT);
	}

	assert_eq!(
		(
			first,
			again,
			answers.answer("copy-past-the-cap", false, AT),
			answers.answer("rotate-1", true, AT),
		),
		(Some(Err(RotateSessionError::Replaced)), None, None, Some(Ok(())))
	);
}
