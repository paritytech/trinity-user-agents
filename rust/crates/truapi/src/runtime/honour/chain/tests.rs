use truapi::latest::HonourDirection;

use super::{PointInfo, PointsLayout, decode_point, point_context, subject_context};

/// The pallet derives aliases in these contexts, so a different one would
/// give the user aliases the chain never sees. The vectors come from the
/// pallet's own `context::subject` and `context::point`.
#[test]
fn contexts_match_the_pallet() {
	let hex = |bytes: [u8; 32]| hex::encode(bytes);

	assert_eq!(
		hex(subject_context(&[1; 32])),
		"eb5adb96e9dda844f7585424f518ea5156ff2f1598d22e80c4b4a6225eddc05a",
	);
	assert_eq!(
		hex(point_context(0)),
		"28f39e1fba0afb804589dc68b2b7d71e65df25de1f41f099da9bf98c2282e72e",
	);
	assert_eq!(
		hex(point_context(255)),
		"dea9127dae5a3a83b91f30371b9534e8bf7e48d64ac8a0c27ea269854490b49f",
	);
}

fn stored_vote() -> Vec<u8> {
	[[2; 32].as_slice(), &[3; 32], &[1], &7u64.to_le_bytes()].concat()
}

fn down_vote() -> PointInfo {
	PointInfo::Vote {
		subject: [2; 32],
		subject_alias: [3; 32],
		direction: HonourDirection::Down,
		last_used_at: 7,
	}
}

/// A runtime without `clear` stores every point as the pallet's `PointInfo`
/// struct, whose second direction variant takes from the score.
#[test]
fn points_without_clear_decode_as_a_vote() {
	assert_eq!(decode_point(PointsLayout::Struct, &stored_vote()).unwrap(), down_vote());
}

/// A runtime with `clear` stores the `PointInfo` enum, whose first variant is
/// the same vote and second a cleared point.
#[test]
fn points_with_clear_decode_a_vote_or_a_cleared_point() {
	let active = [&[0][..], &stored_vote()].concat();
	let cleared = [&[1][..], &9u64.to_le_bytes()].concat();

	assert_eq!(decode_point(PointsLayout::Enum, &active).unwrap(), down_vote());
	assert_eq!(
		decode_point(PointsLayout::Enum, &cleared).unwrap(),
		PointInfo::Cleared { cleared_at: 9 },
	);
}
