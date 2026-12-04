//! Which backend serves a plan target for a product on Levity.
//!
//! A product starts on Levity, the free backend, and stays on Capacity once
//! it has a bucket there. While it is on Levity, `max_price` decides whether
//! paid storage may serve a target free storage cannot:
//!
//! | `max_price` | Fits Levity's terms | Result |
//! | --- | --- | --- |
//! | any | yes | Levity, free |
//! | 0 | no | not available, with Levity's latest end |
//! | above 0 | no | Capacity, paid, if the product has written nothing to Levity yet |
//!
//! Moving a product's files from Levity to Capacity is not built yet, so a
//! product that wrote to Levity cannot get a paid plan. The caller turns a
//! paid route into "not available" when the stack offers no Capacity.

use super::levity::FreeTermsError;

/// Whether a product on Levity has written anything there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LevityContents {
	/// Nothing yet, so the product can start on Capacity instead.
	Empty,
	/// A root exists, and its files would have to move.
	Written,
}

/// Where a plan target goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanRoute {
	/// Levity serves it for free, until this Bulletin block.
	Free {
		/// The block the plan ends at.
		until_block: u32,
	},
	/// Capacity serves it, for a price.
	Paid,
}

/// Why no backend serves a plan target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum RouteError {
	/// The target has fewer bytes than the product stores.
	BelowUsage,
	/// No backend offers the target within the price the product accepts.
	NotAvailable {
		/// The furthest end the plan could have, in seconds since the Unix
		/// epoch, or `None` if nothing fits.
		latest_funded_until: Option<u64>,
	},
}

/// Route a target for a product on Levity, given how the target fits
/// Levity's terms (`free`), the most the product lets the user pay, and what
/// the product has on Levity.
pub fn route_plan(
	free: Result<u32, FreeTermsError>,
	max_price: u128,
	contents: LevityContents,
) -> Result<PlanRoute, RouteError> {
	match free {
		Ok(until_block) => Ok(PlanRoute::Free { until_block }),
		Err(FreeTermsError::BelowUsage) => Err(RouteError::BelowUsage),
		Err(FreeTermsError::NotAvailable { latest_funded_until }) if max_price == 0 => {
			Err(RouteError::NotAvailable { latest_funded_until: Some(latest_funded_until) })
		},
		Err(FreeTermsError::NotAvailable { .. }) if contents == LevityContents::Written => {
			Err(RouteError::NotAvailable { latest_funded_until: None })
		},
		Err(FreeTermsError::NotAvailable { .. }) => Ok(PlanRoute::Paid),
	}
}

#[cfg(test)]
mod tests;
