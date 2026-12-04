//! [`FreeTerms`]: the terms Levity offers a plan on, and what a target needs.
//!
//! Levity's storage is free, and Bulletin keeps data for one retention period
//! at a time, so a plan may end at most one retention period from now. Bytes
//! are bounded by the person's claims, which only the claim itself tells.

/// Bulletin's block time, in seconds.
const BULLETIN_BLOCK_SECS: u64 = 6;

/// Levity's terms, as of one moment.
pub struct FreeTerms {
	/// Now, in seconds since the Unix epoch.
	pub now: u64,
	/// The Bulletin head at `now`.
	pub now_block: u32,
	/// How many blocks Bulletin keeps data for.
	pub retention: u32,
}

/// Why a target does not fit Levity's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum FreeTermsError {
	/// The target has fewer bytes than the product stores.
	#[display("the target is below what the product stores")]
	BelowUsage,
	/// The target ends in the past or further ahead than Levity keeps data.
	#[display("the target ends outside Levity's terms")]
	NotAvailable {
		/// The furthest end a free plan can have, in seconds since the Unix
		/// epoch.
		latest_funded_until: u64,
	},
}

impl FreeTerms {
	/// The furthest end a free plan can have, in seconds since the Unix epoch.
	pub fn latest_funded_until(&self) -> u64 {
		self.now.saturating_add(u64::from(self.retention) * BULLETIN_BLOCK_SECS)
	}

	/// Check a target of `bytes` until `funded_until` against these terms, for
	/// a product that stores `used_bytes`. Returns the Bulletin block the
	/// target ends at.
	pub fn check(
		&self,
		used_bytes: u64,
		bytes: u64,
		funded_until: u64,
	) -> Result<u32, FreeTermsError> {
		if bytes < used_bytes {
			return Err(FreeTermsError::BelowUsage);
		}
		let latest_funded_until = self.latest_funded_until();
		if funded_until <= self.now || funded_until > latest_funded_until {
			return Err(FreeTermsError::NotAvailable { latest_funded_until });
		}
		Ok(self.block_at(funded_until))
	}

	/// The first Bulletin block at or after `time`, in seconds since the Unix
	/// epoch.
	pub fn block_at(&self, time: u64) -> u32 {
		let blocks = time.saturating_sub(self.now).div_ceil(BULLETIN_BLOCK_SECS);
		self.now_block.saturating_add(u32::try_from(blocks).unwrap_or(u32::MAX))
	}
}
