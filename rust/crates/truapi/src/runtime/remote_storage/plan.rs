//! Which agreement operations reach a target plan, and what they cost.
//!
//! A target is a total, not an amount to add. The pallet charges
//! `top_up_agreement` for the added bytes over the time the agreement has
//! left, and `extend_agreement` for all of the agreement's bytes from now until
//! the new end. Extending first and topping up second therefore charges
//! exactly `price_per_byte × bytes × duration` for the target, with no part of
//! it paid twice.

use super::chain::{Agreement, AgreementChange, AnchorClock, ProviderSettings};

/// A plan a product asks for: total bytes, funded until a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanTarget {
	/// Total bytes the product may store.
	pub bytes: u64,
	/// When the plan stays funded until, in seconds since the Unix epoch.
	pub funded_until: u64,
}

/// What reaching a target takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanSteps {
	/// Open a bucket with an agreement for `max_bytes` over `duration`.
	NewBucket {
		/// Bytes of the agreement.
		max_bytes: u64,
		/// Duration of the agreement, in anchor blocks.
		duration: u32,
		/// Its price.
		price: u128,
	},
	/// Change the live agreement, in order.
	Change {
		/// The changes, each with its price.
		changes: Vec<PricedChange>,
	},
	/// Open a smaller agreement when the live one ends. An agreement cannot
	/// shrink, so the smaller plan waits, and is paid then.
	Deferred {
		/// Bytes of the next agreement.
		max_bytes: u64,
		/// Duration of the next agreement from the live one's end, in anchor
		/// blocks.
		duration: u32,
		/// Its price at the provider's current price.
		price: u128,
	},
}

impl PlanSteps {
	/// What the steps cost in total.
	pub fn price(&self) -> u128 {
		match self {
			Self::NewBucket { price, .. } | Self::Deferred { price, .. } => *price,
			Self::Change { changes } => changes.iter().map(|change| change.price).sum(),
		}
	}
}

/// An agreement change and what it costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PricedChange {
	/// The change.
	pub change: AgreementChange,
	/// Its price.
	pub price: u128,
}

/// Why a target cannot be reached.
#[derive(Clone, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum PlanError {
	/// The target has fewer bytes than the bucket holds.
	#[display("the bucket holds more than the plan allows")]
	BelowUsage,
	/// The agreement has expired, so it can no longer be extended or topped up.
	#[display("the plan has lapsed")]
	Lapsed,
	/// `funded_until` is not in the future.
	#[display("funded_until is not in the future")]
	InThePast,
	/// The provider does not accept agreements of the duration the target
	/// needs.
	#[display("the provider accepts plans of {min_blocks} to {max_blocks} blocks")]
	DurationOutOfRange {
		/// Shortest duration the provider accepts, in anchor blocks.
		min_blocks: u32,
		/// Longest duration the provider accepts, in anchor blocks.
		max_blocks: u32,
	},
}

/// The steps from `agreement` (none for a product with no bucket) to
/// `target`, at `provider`'s prices, when it is `now` (seconds since the Unix
/// epoch) and the bucket holds `used_bytes`.
pub fn plan_steps(
	agreement: Option<&Agreement>,
	provider: &ProviderSettings,
	clock: &AnchorClock,
	now: u64,
	used_bytes: u64,
	target: &PlanTarget,
) -> Result<PlanSteps, PlanError> {
	if target.bytes < used_bytes {
		return Err(PlanError::BelowUsage);
	}
	let duration = blocks_until(clock, now, target.funded_until)?;
	let check_duration = |blocks: u32| {
		if (provider.min_duration..=provider.max_duration).contains(&blocks) {
			Ok(())
		} else {
			Err(PlanError::DurationOutOfRange {
				min_blocks: provider.min_duration,
				max_blocks: provider.max_duration,
			})
		}
	};
	let Some(agreement) = agreement else {
		check_duration(duration)?;
		return Ok(PlanSteps::NewBucket {
			max_bytes: target.bytes,
			duration,
			price: provider.price_of(target.bytes, duration),
		});
	};
	let Some(remaining) =
		agreement.expires_at.checked_sub(clock.block).filter(|blocks| *blocks > 0)
	else {
		return Err(PlanError::Lapsed);
	};
	if target.bytes < agreement.max_bytes {
		let duration = duration.saturating_sub(remaining);
		return Ok(PlanSteps::Deferred {
			max_bytes: target.bytes,
			duration,
			price: provider.price_of(target.bytes, duration),
		});
	}
	let mut changes = Vec::new();
	let mut remaining_after = remaining;
	if duration > remaining {
		check_duration(duration)?;
		changes.push(PricedChange {
			change: AgreementChange::Extend { duration },
			price: provider.price_of(agreement.max_bytes, duration),
		});
		remaining_after = duration;
	}
	let added = target.bytes - agreement.max_bytes;
	if added > 0 {
		changes.push(PricedChange {
			change: AgreementChange::TopUp { bytes: added },
			price: provider.price_of(added, remaining_after),
		});
	}
	Ok(PlanSteps::Change { changes })
}

/// When an agreement ending at anchor block `expires_at` stops being funded,
/// in seconds since the Unix epoch, when it is `now`.
pub fn funded_until(clock: &AnchorClock, now: u64, expires_at: u32) -> u64 {
	let blocks = u64::from(expires_at.saturating_sub(clock.block));
	now.saturating_add(blocks.saturating_mul(clock.block_time_millis) / 1000)
}

/// Anchor blocks from `now` until `until`, both in seconds since the Unix
/// epoch, rounded up, so the plan lasts at least that long.
fn blocks_until(clock: &AnchorClock, now: u64, until: u64) -> Result<u32, PlanError> {
	let seconds = until
		.checked_sub(now)
		.filter(|seconds| *seconds > 0)
		.ok_or(PlanError::InThePast)?;
	let blocks = seconds.saturating_mul(1000).div_ceil(clock.block_time_millis.max(1));
	Ok(u32::try_from(blocks).unwrap_or(u32::MAX))
}
