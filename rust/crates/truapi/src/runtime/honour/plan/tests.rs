use truapi::latest::HonourDirection::{self, Down, Up};

use super::{PointChoice, Reservation, UserPoints};
use crate::{
	platform::{HonourNotice, HonourRemovedVote},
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

fn this_subject(point: u8, direction: HonourDirection, vote_time: u64) -> PointChoice {
	PointChoice { point, removed: Some(HonourRemovedVote::ThisSubject { direction, vote_time }) }
}

fn free(point: u8) -> PointChoice {
	PointChoice { point, removed: None }
}

/// The runtime rejects a second vote in the same direction, and any second
/// vote before `clear` exists, after the user confirmed it.
#[test]
fn a_vote_the_runtime_rejects_is_already_voted() {
	let points = points(&[(3, vote(SUBJECT_ALIAS, Up, 0))]);

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		Err(HonourNotice::AlreadyVoted)
	);
	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Down, WithoutClear),
		Err(HonourNotice::AlreadyVoted)
	);
}

/// The runtime takes a change of direction only through the point of the
/// vote, once that point thawed.
#[test]
fn a_change_of_direction_moves_the_point_of_the_vote() {
	let thawed = points(&[(3, vote(SUBJECT_ALIAS, Up, NOW - FREEZE))]);
	let frozen = points(&[(3, vote(SUBJECT_ALIAS, Up, NOW - 10))]);

	assert_eq!(
		user(&thawed).plan_vote(&SUBJECT_ALIAS, Down, WithClear),
		Ok(this_subject(3, Up, NOW - FREEZE)),
	);
	assert_eq!(
		user(&frozen).plan_vote(&SUBJECT_ALIAS, Down, WithClear),
		Err(HonourNotice::ChangeTooSoon { available_at: NOW - 10 + FREEZE }),
	);
}

/// A free point costs the user nothing, so it is used before any other.
#[test]
fn a_new_vote_takes_the_first_free_point() {
	let points = points(&[(0, vote(OTHER_ALIAS, Up, 0))]);

	assert_eq!(user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear), Ok(free(1)));
}

/// A cleared point contains no vote, so it is used before a vote moves.
#[test]
fn without_a_free_point_a_thawed_cleared_point_is_used_before_a_vote_moves() {
	let points = all_used(|point| match point {
		9 => PointInfo::Cleared { cleared_at: NOW - FREEZE },
		_ => vote(OTHER_ALIAS, Up, 0),
	});

	assert_eq!(user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear), Ok(free(9)));
}

/// The sheet shows the vote on another subject that the new vote removes.
#[test]
fn without_a_free_point_the_vote_cast_longest_ago_moves() {
	let points =
		all_used(|point| vote(OTHER_ALIAS, Down, if point == 7 { 0 } else { NOW - FREEZE }));

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		Ok(PointChoice {
			point: 7,
			removed: Some(HonourRemovedVote::OtherSubject { direction: Down, vote_time: 0 }),
		}),
	);
}

#[test]
fn without_a_movable_point_the_notice_shows_when_the_first_thaws() {
	let points = all_used(|point| vote(OTHER_ALIAS, Up, NOW - 50 + u64::try_from(point).unwrap()));

	assert_eq!(
		user(&points).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		Err(HonourNotice::NoPointAvailable { available_at: NOW - 50 + FREEZE }),
	);
}

/// The chain rejects the second of two transactions through one point, and
/// the second vote on one subject, after their users confirmed them.
#[test]
fn votes_and_clears_in_progress_reserve_their_point_and_subject() {
	let points = points(&[(1, vote(OTHER_ALIAS, Up, 0))]);
	let on_subject = [Reservation { point_alias: alias(0), subject_alias: SUBJECT_ALIAS }];
	let on_free_point = [Reservation { point_alias: alias(0), subject_alias: [9; 32] }];
	let on_voted_point = [Reservation { point_alias: alias(1), subject_alias: [9; 32] }];
	let user = |in_progress| UserPoints { points: &points, in_progress, now: NOW, freeze: FREEZE };

	assert_eq!(
		user(&on_subject).plan_vote(&SUBJECT_ALIAS, Up, WithClear),
		Err(HonourNotice::InProgress)
	);
	assert_eq!(user(&on_subject).plan_clear(&SUBJECT_ALIAS), Err(HonourNotice::InProgress));
	assert_eq!(user(&on_free_point).plan_vote(&SUBJECT_ALIAS, Up, WithClear), Ok(free(2)));
	assert_eq!(user(&on_free_point).plan_clear(&OTHER_ALIAS), Ok(this_subject(1, Up, 0)));
	assert_eq!(user(&on_voted_point).plan_clear(&OTHER_ALIAS), Err(HonourNotice::InProgress));
}

#[test]
fn a_clear_withdraws_the_vote_once_its_point_thawed() {
	let thawed = points(&[(4, vote(SUBJECT_ALIAS, Down, NOW - FREEZE))]);
	let frozen = points(&[(4, vote(SUBJECT_ALIAS, Down, NOW - 10))]);

	assert_eq!(user(&points(&[])).plan_clear(&SUBJECT_ALIAS), Err(HonourNotice::NotVoted));
	assert_eq!(user(&thawed).plan_clear(&SUBJECT_ALIAS), Ok(this_subject(4, Down, NOW - FREEZE)));
	assert_eq!(
		user(&frozen).plan_clear(&SUBJECT_ALIAS),
		Err(HonourNotice::ClearTooSoon { available_at: NOW - 10 + FREEZE }),
	);
}
