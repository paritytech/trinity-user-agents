//! A4 · Privacy policy: how much availability the user gives up for privacy,
//! carried as data.
//!
//! Components read only the values, never a preset's name, and each applies
//! its own logic to them (invariant 1). The age cutoff bounds the policy
//! through [`PrivacyPolicy::recycle_age`]; the token reserve bounds it in D1.

use core::time::Duration;

use parity_scale_codec::{Decode, Encode, Error, Input};

use super::ChainParams;

/// The three privacy settings the shipped wallets offer the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PrivacyPreset {
	/// [`PrivacyPolicy::fastest`].
	Fastest,
	/// [`PrivacyPolicy::balanced`].
	Balanced,
	/// [`PrivacyPolicy::most_private`].
	MostPrivate,
}

impl PrivacyPreset {
	/// The policy this setting stands for, with the readiness values
	/// `thresholds` gives it.
	pub fn policy(self, thresholds: &PrivacyThresholds) -> PrivacyPolicy {
		match self {
			Self::Fastest => PrivacyPolicy::fastest(),
			Self::Balanced => PrivacyPolicy::balanced(&thresholds.balanced),
			Self::MostPrivate => PrivacyPolicy::most_private(&thresholds.most_private),
		}
	}
}

/// When an entry is ready under one setting. It is ready at a ring fill, or
/// after a time that is shorter the more members of the ring are not unloaded
/// yet.
///
/// The ring fill is at most 100 percent, which [`ReadinessThresholds::new`] checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadinessThresholds {
	ring_fill: u8,
	time: Duration,
	members: u32,
}

impl ReadinessThresholds {
	/// Thresholds with the percentage of [`ReadyRule::RingFill`], and with the time
	/// and the members of [`ReadyRule::SharedTime`].
	pub fn new(ring_fill: u8, time: Duration, members: u32) -> Result<Self, PolicyError> {
		check_percentage(ring_fill)?;
		Ok(Self { ring_fill, time, members })
	}

	fn ready_rules(&self) -> Vec<ReadyRule> {
		let Self { ring_fill, time, members } = *self;
		vec![ReadyRule::RingFill(ring_fill), ReadyRule::SharedTime { time, members }]
	}
}

/// The readiness values of the settings that wait. *Fastest* does not wait, so
/// it has none.
///
/// The shipped wallets can replace them from their remote configuration. The
/// default is what both wallets bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivacyThresholds {
	/// For *Balanced*.
	pub balanced: ReadinessThresholds,
	/// For *Most private*.
	pub most_private: ReadinessThresholds,
}

impl Default for PrivacyThresholds {
	fn default() -> Self {
		let time = Duration::from_mins(10);
		Self {
			balanced: ReadinessThresholds { ring_fill: 20, time, members: 8 },
			most_private: ReadinessThresholds { ring_fill: 90, time, members: 16 },
		}
	}
}

/// The user's privacy choice, as the components read it.
///
/// Every policy can be applied, because [`PrivacyPolicy::new`] refuses the values
/// that no component could use. Decoding a stored policy goes through it too.
#[derive(Clone, Debug, PartialEq, Eq, Encode)]
pub struct PrivacyPolicy(PolicyValues);

impl Decode for PrivacyPolicy {
	fn decode<Source: Input>(input: &mut Source) -> Result<Self, Error> {
		let values = PolicyValues::decode(input)?;
		Self::new(values).map_err(|error| Error::from("invalid policy").chain(error.to_string()))
	}
}

/// The values of a [`PrivacyPolicy`], not checked yet.
///
/// The core database stores their SCALE encoding, so the order of the fields and
/// of the variants inside them must not change.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct PolicyValues {
	/// When an entry counts as ready: when any of these rules holds.
	pub ready_when: Vec<ReadyRule>,
	/// The coin age from which the recycling sweep takes a coin, before the age
	/// cutoff bounds it.
	pub recycle_at: RecycleAge,
	/// How much of a purse's total, in percent, may be unavailable when the
	/// recycling sweep admits another coin.
	pub max_unavailable_share: u8,
	/// Whether a spend the user starts may take held-back value.
	pub held_back_for_user: HeldBackSpend,
	/// Whether a spend layer 2 makes for a product may take held-back value.
	pub held_back_for_products: HeldBackSpend,
	/// Whether moving value between purses goes through the recycler.
	pub move_through_recycler: bool,
}

/// One readiness rule for an entry whose key its ring's root includes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum ReadyRule {
	/// Ready once the root includes this percentage of the ring size, rounded
	/// up.
	RingFill(u8),
	/// Ready `time * members / unclaimed` after the entry's key was first
	/// observed included, where `unclaimed` is how many included members are
	/// not unloaded yet. So `members` unclaimed members make it ready after
	/// `time`, and twice as many after half of it.
	SharedTime {
		/// The waiting time with `members` unclaimed members.
		time: Duration,
		/// The number of unclaimed members `time` is given for.
		members: u32,
	},
}

/// How full an entry's ring is, and how many of its keys can still hide the
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingOccupancy {
	/// How many members a full ring has.
	pub size: u32,
	/// How many members the ring's root includes.
	pub included: u32,
	/// How many of them an unload has marked. `None` while that is not known.
	pub unloaded: Option<u32>,
}

impl RingOccupancy {
	/// How many included members are not unloaded yet, or none while that is
	/// not known.
	fn unclaimed_members(&self) -> Option<u32> {
		self.unloaded.map(|unloaded| self.included.saturating_sub(unloaded))
	}

	/// Whether the root includes `percent` of the ring size, rounded up.
	fn includes_percent_of_size(&self, percent: u8) -> bool {
		let required = (u64::from(self.size) * u64::from(percent)).div_ceil(100);
		u64::from(self.included) >= required
	}
}

impl ReadyRule {
	/// How long after its key was first observed included an entry in `ring`
	/// becomes ready by this rule.
	///
	/// Zero when the ring alone makes it ready. `None` when it does not become
	/// ready by waiting, because the ring is not full enough, or the number of
	/// unclaimed members is zero or not known.
	pub fn waiting_time(&self, ring: &RingOccupancy) -> Option<Duration> {
		match *self {
			Self::RingFill(percent) => {
				ring.includes_percent_of_size(percent).then_some(Duration::ZERO)
			},
			Self::SharedTime { time, members } => {
				time.saturating_mul(members).checked_div(ring.unclaimed_members()?)
			},
		}
	}
}

/// The coin age from which the recycling sweep takes a coin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum RecycleAge {
	/// This age.
	Age(u32),
	/// The age cutoff divided by this, rounded down, and at least 1.
	CutoffDividedBy(u32),
}

/// Whether a spend may take held-back value when the value that is not held
/// back does not cover it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum HeldBackSpend {
	/// It does not.
	Never,
	/// Only once the user has confirmed it.
	AfterConfirmation,
	/// Without asking.
	Always,
}

/// Who asked for a spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Initiator {
	/// The user.
	User,
	/// Layer 2, for a product.
	Product,
}

impl PrivacyPolicy {
	/// The policy with `values`, or why no component could apply them.
	pub fn new(values: PolicyValues) -> Result<Self, PolicyError> {
		if values.ready_when.is_empty() {
			return Err(PolicyError::NoReadyRule);
		}
		values.percentages().try_for_each(check_percentage)?;
		if values.recycle_at == RecycleAge::CutoffDividedBy(0) {
			return Err(PolicyError::ZeroDivisor);
		}
		Ok(Self(values))
	}

	/// The values of the policy.
	pub fn values(&self) -> &PolicyValues {
		&self.0
	}

	/// Whether a spend that `initiator` asked for may take held-back value.
	pub fn held_back_spend(&self, initiator: Initiator) -> HeldBackSpend {
		match initiator {
			Initiator::User => self.0.held_back_for_user,
			Initiator::Product => self.0.held_back_for_products,
		}
	}

	/// The coin age from which the recycling sweep takes a coin. It is no later
	/// than the age cutoff, so no policy postpones recycling past it.
	pub fn recycle_age(&self, params: &ChainParams) -> u32 {
		let cutoff = u32::from(params.age_cutoff());
		let age = match self.0.recycle_at {
			RecycleAge::Age(age) => age,
			RecycleAge::CutoffDividedBy(divisor) => (cutoff / divisor).max(1),
		};
		age.min(cutoff)
	}

	/// The shipped wallet's *Fastest* setting, the initial policy of a host
	/// that follows it.
	pub fn fastest() -> Self {
		Self(PolicyValues {
			ready_when: vec![ReadyRule::RingFill(0)],
			recycle_at: RecycleAge::CutoffDividedBy(1),
			max_unavailable_share: 0,
			held_back_for_user: HeldBackSpend::AfterConfirmation,
			held_back_for_products: HeldBackSpend::Always,
			move_through_recycler: false,
		})
	}

	/// The shipped wallet's *Balanced* setting, with these readiness values.
	pub fn balanced(thresholds: &ReadinessThresholds) -> Self {
		Self(PolicyValues {
			ready_when: thresholds.ready_rules(),
			recycle_at: RecycleAge::CutoffDividedBy(3),
			max_unavailable_share: 20,
			held_back_for_user: HeldBackSpend::AfterConfirmation,
			held_back_for_products: HeldBackSpend::AfterConfirmation,
			move_through_recycler: true,
		})
	}

	/// The shipped wallet's *Most private* setting, with these readiness
	/// values.
	pub fn most_private(thresholds: &ReadinessThresholds) -> Self {
		Self(PolicyValues {
			ready_when: thresholds.ready_rules(),
			recycle_at: RecycleAge::Age(1),
			max_unavailable_share: 100,
			held_back_for_user: HeldBackSpend::Never,
			held_back_for_products: HeldBackSpend::Never,
			move_through_recycler: true,
		})
	}
}

impl PolicyValues {
	/// Every percentage in the values, which are the share and the fill of each ring
	/// rule.
	fn percentages(&self) -> impl Iterator<Item = u8> {
		let ring_fills = self.ready_when.iter().filter_map(|rule| match rule {
			ReadyRule::RingFill(percent) => Some(*percent),
			ReadyRule::SharedTime { .. } => None,
		});
		core::iter::once(self.max_unavailable_share).chain(ring_fills)
	}
}

/// Refuses a percentage above 100.
fn check_percentage(percent: u8) -> Result<(), PolicyError> {
	if percent > 100 {
		return Err(PolicyError::PercentAbove100(percent));
	}
	Ok(())
}

/// Why the values of a policy are refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
pub enum PolicyError {
	/// They have no readiness rule, so no entry could ever be ready.
	#[display("the policy has no readiness rule")]
	NoReadyRule,
	/// The share or a ring percentage is above 100.
	#[display("a percentage in the policy is {_0}, above 100")]
	PercentAbove100(#[error(not(source))] u8),
	/// The recycle age divides the cutoff by zero.
	#[display("the policy divides the age cutoff by zero")]
	ZeroDivisor,
}

#[cfg(test)]
mod tests;
