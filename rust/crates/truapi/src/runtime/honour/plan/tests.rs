use truapi::latest::HonourDirection::{self, Down, Up};

use super::{ClearPlan, Reservation, UserPoints, VotePlan};
use crate::{
	platform::HonourRemovedVote,
	runtime::honour::{HonourRuntime::*, PointInfo},
};

const SUBJECT_ALIAS: [u8; 32] = [1; 32];
const OTHER_ALIAS: [u8; 32] = [2; 32];
const FREEZE: u64 = 100;
const NOW: u64 = 1_000;

fn vote(subject_alias: [u8; 32], direction: HonourDirection, last_used_at: u64) -> PointInfo {
	PointInfo::Vote { subject: [0; 32], subject_alias, direction, last_used_at }
}

fn alias(point: usize) -> [u8; 32] {
	[u8::try_from(point).unwrap(); 32]
}

/// 256 points: `used` at their index, every other one free.
fn points(used: &[(usize, PointInfo)]) -> Vec<([u8; 32], Option<PointInfo>)> {
	(0..256)
		.map(|point| {
			let info = used.iter().find(|(index, _)| *index == point).map(|(_, info)| info);
			(alias(point), info.cloned())
		})
		.collect()
}

/// Every point used, with what `info` gives for its index.
fn all_used(info: impl Fn(usize) -> PointInfo) -> Vec<([u8; 32], Option<PointInfo>)> {
	(0..256).map(|point| (alias(point), Some(info(point)))).collect()
}

fn user(points: &[([u8; 32], Option<PointInfo>)]) -> UserPoints<'_> {
	UserPoints { points, in_progress: &[], now: NOW, freeze: FREEZE }
}

fn removed(direction: HonourDirection, voted_at: u64) -> Option<HonourRemovedVote> {
	Some(HonourRemovedVote { direction, voted_at })
}

/// The runtime rejects a second vote in the same direction, and any second
/// vote before `clear` exists, after the user confirmed it.
#[test]
fn a_vote_the_runtime_rejects_is_already_voted() {
	let points = points(&[(3, vote(SUBJECT_ALIAS, Up, 0))]);

	assert_eq!(user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear), VotePlan::AlreadyVoted);
	assert_eq!(user(&points).plan_vote(&SUBJECT_ALIAS, Down, WithoutClear), VotePlan::AlreadyVoted);
}

/// The runtime takes a change of direction only through the point that
/// holds the vote, once that point thawed.
#[test]
fn a_change_of_direction_moves_the_point_that_holds_the_vote() {
	let thawed = points(&[(3, vote(SUBJECT_ALIAS, Up, NOW - FREEZE))]);
	let frozen = points(&[(3, vote(SUBJECT_ALIAS, Up, NOW - 10))]);

	assert_eq!(
		user(&thawed).plan_vote(&SUBJECT_ALIAS, Down, WithClear),
		VotePlan::Cast { point: 3, removed: removed(Up, NOW - FREEZE) },
	);
	assert_eq!(
		user(&frozen).plan_vote(&SUBJECT_ALIAS, Down, WithClear),
		VotePlan::ChangeTooSoon { available_at: NOW - 10 + FREEZE },
	);
}

/// A free point costs the user nothing, so it is used before any other.
#[test]
fn a_new_vote_takes_the_first_free_point() {
	let points = points(&[(0, vote(OTHER_ALIAS, Up, 0))]);

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		VotePlan::Cast { point: 1, removed: None }
	);
}

/// A cleared point holds no vote, so it is used before a vote moves.
#[test]
fn without_a_free_point_a_thawed_cleared_point_is_used_before_a_vote_moves() {
	let points = all_used(|point| match point {
		9 => PointInfo::Cleared { cleared_at: NOW - FREEZE },
		_ => vote(OTHER_ALIAS, Up, 0),
	});

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		VotePlan::Cast { point: 9, removed: None }
	);
}

#[test]
fn without_a_free_point_the_vote_cast_longest_ago_moves() {
	let points =
		all_used(|point| vote(OTHER_ALIAS, Down, if point == 7 { 0 } else { NOW - FREEZE }));

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		VotePlan::Cast { point: 7, removed: removed(Down, 0) },
	);
}

#[test]
fn without_a_movable_point_the_first_to_thaw_is_named() {
	let points = all_used(|point| vote(OTHER_ALIAS, Up, NOW - 50 + u64::try_from(point).unwrap()));

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		VotePlan::NoPointAvailable { available_at: NOW - 50 + FREEZE },
	);
}

/// The chain rejects the second of two transactions through one point, and
/// the second vote on one subject, after their users confirmed them.
#[test]
fn votes_and_clears_in_progress_keep_their_point_and_subject() {
	let points = points(&[(1, vote(OTHER_ALIAS, Up, 0))]);
	let on_subject = [Reservation { point_alias: alias(0), subject_alias: SUBJECT_ALIAS }];
	let on_point = [Reservation { point_alias: alias(0), subject_alias: [9; 32] }];
	let user = |in_progress| UserPoints { points: &points, in_progress, now: NOW, freeze: FREEZE };

	assert_eq!(user(&on_subject).plan_vote(&SUBJECT_ALIAS, Up, WithClear), VotePlan::InProgress);
	assert_eq!(user(&on_subject).plan_clear(&SUBJECT_ALIAS), ClearPlan::InProgress);
	assert_eq!(
		user(&on_point).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		VotePlan::Cast { point: 2, removed: None },
	);
	assert_eq!(
		user(&on_point).plan_clear(&OTHER_ALIAS),
		ClearPlan::Clear { point: 1, removed: HonourRemovedVote { direction: Up, voted_at: 0 } }
	);
}

#[test]
fn a_clear_withdraws_the_vote_once_its_point_thawed() {
	let thawed = points(&[(4, vote(SUBJECT_ALIAS, Down, NOW - FREEZE))]);
	let frozen = points(&[(4, vote(SUBJECT_ALIAS, Down, NOW - 10))]);

	assert_eq!(user(&points(&[])).plan_clear(&SUBJECT_ALIAS), ClearPlan::NotVoted);
	assert_eq!(
		user(&thawed).plan_clear(&SUBJECT_ALIAS),
		ClearPlan::Clear {
			point: 4,
			removed: HonourRemovedVote { direction: Down, voted_at: NOW - FREEZE },
		}
	);
	assert_eq!(
		user(&frozen).plan_clear(&SUBJECT_ALIAS),
		ClearPlan::ClearTooSoon { available_at: NOW - 10 + FREEZE },
	);
}
