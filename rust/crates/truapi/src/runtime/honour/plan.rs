//! Which point a vote or a clear uses, from the user's points as the chain
//! stores them and the votes and clears in progress on this device.

use truapi::latest::HonourDirection;

use super::{HonourRuntime, PointInfo};
use crate::platform::HonourRemovedVote;

/// What a vote on one subject does with the user's points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VotePlan {
	/// Vote with `point`, which removes the vote it holds now, if any.
	Cast {
		/// The point to vote with.
		point: u8,
		/// The vote the point holds now: the user's vote on this subject for a
		/// change of direction, or on another subject.
		removed: Option<HonourRemovedVote>,
	},
	/// A vote or clear on the subject, or on the point that holds its vote,
	/// is in progress.
	InProgress,
	/// The user has a vote on the subject in this direction, or in either
	/// direction on a runtime without `clear`.
	AlreadyVoted,
	/// The user's vote on the subject is in the other direction, and its
	/// point is frozen until `available_at`.
	ChangeTooSoon {
		/// Chain time the point can move again.
		available_at: u64,
	},
	/// Every point is frozen or used by a vote or clear in progress.
	NoPointAvailable {
		/// Chain time the first frozen point is free.
		available_at: u64,
	},
}

/// What a clear of one subject's vote does with the user's points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClearPlan {
	/// Clear `point`, which holds the vote.
	Clear {
		/// The point that holds the vote.
		point: u8,
		/// The vote the clear withdraws.
		removed: HonourRemovedVote,
	},
	/// A vote or clear on the subject, or on the point that holds its vote,
	/// is in progress.
	InProgress,
	/// The user has no vote on the subject.
	NotVoted,
	/// The point that holds the vote is frozen until `available_at`.
	ClearTooSoon {
		/// Chain time the point can be cleared.
		available_at: u64,
	},
}

/// The point and subject aliases of a vote or clear that has no final
/// status yet. The chain may not show it, so no other vote or clear uses
/// them.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// A point by index, with its alias and the vote it holds.
struct HeldVote<'a> {
	point: u8,
	alias: &'a [u8; 32],
	direction: HonourDirection,
	last_used_at: u64,
}

impl HeldVote<'_> {
	fn removed(&self) -> HonourRemovedVote {
		HonourRemovedVote { direction: self.direction, voted_at: self.last_used_at }
	}
}

impl UserPoints<'_> {
	/// Plans a vote in `direction` on the subject whose alias is
	/// `subject_alias`. A new vote takes a free point, then the movable point
	/// cleared longest ago, then the movable vote cast longest ago.
	pub fn plan_vote(
		&self,
		subject_alias: &[u8; 32],
		direction: HonourDirection,
		runtime: HonourRuntime,
	) -> VotePlan {
		if self.subject_in_progress(subject_alias) {
			return VotePlan::InProgress;
		}
		if let Some(vote) = self.vote_on(subject_alias) {
			if vote.direction == direction || runtime == HonourRuntime::WithoutClear {
				return VotePlan::AlreadyVoted;
			}
			if self.point_in_progress(vote.alias) {
				return VotePlan::InProgress;
			}
			let available_at = self.available_at(vote.last_used_at);
			if available_at > self.now {
				return VotePlan::ChangeTooSoon { available_at };
			}
			return VotePlan::Cast { point: vote.point, removed: Some(vote.removed()) };
		}
		let candidates = (0..=u8::MAX)
			.zip(self.points)
			.filter(|(_, (alias, _))| !self.point_in_progress(alias))
			.map(|(point, (_, info))| (point, info.as_ref()));
		if let Some((point, _)) = candidates.clone().find(|(_, info)| info.is_none()) {
			return VotePlan::Cast { point, removed: None };
		}
		let used = candidates.filter_map(|(point, info)| Some((point, info?)));
		let movable = used
			.clone()
			.filter(|(_, info)| self.available_at(info.last_used_at()) <= self.now)
			.min_by_key(|(_, info)| (matches!(info, PointInfo::Vote { .. }), info.last_used_at()));
		match movable {
			Some((point, PointInfo::Cleared { .. })) => VotePlan::Cast { point, removed: None },
			Some((point, PointInfo::Vote { direction, last_used_at, .. })) => VotePlan::Cast {
				point,
				removed: Some(HonourRemovedVote { direction: *direction, voted_at: *last_used_at }),
			},
			None => VotePlan::NoPointAvailable {
				available_at: used
					.map(|(_, info)| self.available_at(info.last_used_at()))
					.min()
					.unwrap_or(self.now),
			},
		}
	}

	/// Plans a clear of the vote on the subject whose alias is
	/// `subject_alias`.
	pub fn plan_clear(&self, subject_alias: &[u8; 32]) -> ClearPlan {
		if self.subject_in_progress(subject_alias) {
			return ClearPlan::InProgress;
		}
		let Some(vote) = self.vote_on(subject_alias) else {
			return ClearPlan::NotVoted;
		};
		if self.point_in_progress(vote.alias) {
			return ClearPlan::InProgress;
		}
		let available_at = self.available_at(vote.last_used_at);
		if available_at > self.now {
			return ClearPlan::ClearTooSoon { available_at };
		}
		ClearPlan::Clear { point: vote.point, removed: vote.removed() }
	}

	fn vote_on(&self, subject_alias: &[u8; 32]) -> Option<HeldVote<'_>> {
		(0..=u8::MAX).zip(self.points).find_map(|(point, (alias, info))| match info {
			Some(PointInfo::Vote { subject_alias: held, direction, last_used_at, .. })
				if held == subject_alias =>
			{
				Some(HeldVote { point, alias, direction: *direction, last_used_at: *last_used_at })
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
