//! Which point a vote or a clear uses, from the user's points as the chain
//! stores them and the votes and clears in progress on this device.

use truapi::latest::HonourDirection;

use super::{HonourRuntime, PointInfo};
use crate::platform::{HonourNotice, HonourVoteRemoval};

/// The point a vote or clear uses, and the user's vote it removes.
#[derive(Debug, PartialEq, Eq)]
pub struct PointChoice {
	/// The point to use.
	pub point: u8,
	/// The user's vote that the point contains now, if any.
	pub removal: Option<HonourVoteRemoval>,
}

/// The point and subject aliases of a vote or clear that has no final
/// status yet. The chain may not show it, so no other vote or clear uses
/// them.
#[derive(Debug, PartialEq, Eq)]
pub struct Reservation {
	/// The alias of the point it uses.
	pub point_alias: [u8; 32],
	/// The alias of the subject it is on.
	pub subject_alias: [u8; 32],
}

/// The user's points at chain time `now`.
pub struct UserPoints<'a> {
	/// The alias of each point and what it stores, by point index.
	pub points: &'a [([u8; 32], Option<PointInfo>)],
	/// The votes and clears in progress.
	pub in_progress: &'a [Reservation],
	/// The chain's time.
	pub now: u64,
	/// Seconds a point stays frozen after use.
	pub freeze: u64,
}

/// A point by index, with its alias and its vote.
struct PointVote<'a> {
	point: u8,
	alias: &'a [u8; 32],
	direction: HonourDirection,
	last_used_at: u64,
}

impl UserPoints<'_> {
	/// The point a vote in `direction` on the subject whose alias is
	/// `subject_alias` uses, or the notice with the reason it can't be cast. A
	/// new vote takes a free point, then the movable point cleared longest
	/// ago, then the movable vote cast longest ago.
	pub fn plan_vote(
		&self,
		subject_alias: &[u8; 32],
		direction: HonourDirection,
		runtime: HonourRuntime,
	) -> Result<PointChoice, HonourNotice> {
		if self.subject_in_progress(subject_alias) {
			return Err(HonourNotice::InProgress);
		}
		if let Some(vote) = self.vote_on(subject_alias) {
			if vote.direction == direction || runtime == HonourRuntime::WithoutClear {
				return Err(HonourNotice::AlreadyVoted);
			}
			return self
				.movable(&vote, |available_at| HonourNotice::ChangeTooSoon { available_at });
		}
		let candidates = (0..=u8::MAX)
			.zip(self.points)
			.filter(|(_, (alias, _))| !self.point_in_progress(alias))
			.map(|(point, (_, info))| (point, info.as_ref()));
		if let Some((point, _)) = candidates.clone().find(|(_, info)| info.is_none()) {
			return Ok(PointChoice { point, removal: None });
		}
		let used = candidates.filter_map(|(point, info)| Some((point, info?)));
		let movable = used
			.clone()
			.filter(|(_, info)| self.available_at(info.last_used_at()) <= self.now)
			.min_by_key(|(_, info)| (matches!(info, PointInfo::Vote { .. }), info.last_used_at()));
		match movable {
			Some((point, PointInfo::Cleared { .. })) => Ok(PointChoice { point, removal: None }),
			Some((point, PointInfo::Vote { direction, last_used_at, .. })) => Ok(PointChoice {
				point,
				removal: Some(HonourVoteRemoval::OtherSubject {
					direction: *direction,
					vote_time: *last_used_at,
				}),
			}),
			None => Err(HonourNotice::NoPointAvailable {
				available_at: used
					.map(|(_, info)| self.available_at(info.last_used_at()))
					.min()
					.unwrap_or(self.now),
			}),
		}
	}

	/// The point a clear of the vote on the subject whose alias is
	/// `subject_alias` uses, or the notice with the reason it can't be cleared.
	pub fn plan_clear(&self, subject_alias: &[u8; 32]) -> Result<PointChoice, HonourNotice> {
		if self.subject_in_progress(subject_alias) {
			return Err(HonourNotice::InProgress);
		}
		let vote = self.vote_on(subject_alias).ok_or(HonourNotice::NotVoted)?;
		self.movable(&vote, |available_at| HonourNotice::ClearTooSoon { available_at })
	}

	/// `vote`'s point, once no other request uses it and it thawed. Fails
	/// with `too_soon` of when it thaws.
	fn movable(
		&self,
		vote: &PointVote<'_>,
		too_soon: impl FnOnce(u64) -> HonourNotice,
	) -> Result<PointChoice, HonourNotice> {
		if self.point_in_progress(vote.alias) {
			return Err(HonourNotice::InProgress);
		}
		let available_at = self.available_at(vote.last_used_at);
		if available_at > self.now {
			return Err(too_soon(available_at));
		}
		Ok(PointChoice {
			point: vote.point,
			removal: Some(HonourVoteRemoval::ThisSubject {
				direction: vote.direction,
				vote_time: vote.last_used_at,
			}),
		})
	}

	fn vote_on(&self, subject_alias: &[u8; 32]) -> Option<PointVote<'_>> {
		(0..=u8::MAX).zip(self.points).find_map(|(point, (alias, info))| match info {
			Some(PointInfo::Vote {
				subject_alias: voted_alias, direction, last_used_at, ..
			}) if voted_alias == subject_alias => {
				Some(PointVote { point, alias, direction: *direction, last_used_at: *last_used_at })
			},
			_ => None,
		})
	}

	fn subject_in_progress(&self, subject_alias: &[u8; 32]) -> bool {
		self.in_progress
			.iter()
			.any(|reservation| reservation.subject_alias == *subject_alias)
	}

	fn point_in_progress(&self, point_alias: &[u8; 32]) -> bool {
		self.in_progress
			.iter()
			.any(|reservation| reservation.point_alias == *point_alias)
	}

	fn available_at(&self, last_used_at: u64) -> u64 {
		last_used_at.saturating_add(self.freeze)
	}
}

#[cfg(test)]
mod tests;
