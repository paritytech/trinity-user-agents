use super::{LevityContents::{Empty, Written}, PlanRoute, RouteError, route_plan};
use crate::runtime::remote_storage::levity::FreeTermsError;

const LATEST: u64 = 1_000;
const TOO_LONG: Result<u32, FreeTermsError> =
	Err(FreeTermsError::NotAvailable { latest_funded_until: LATEST });

#[test]
fn a_target_free_storage_meets_stays_free_whatever_the_product_would_pay() {
	for max_price in [0, 10] {
		assert_eq!(
			route_plan(Ok(42), max_price, Written),
			Ok(PlanRoute::Free { until_block: 42 }),
			"charging for a target free storage meets would make the user pay for nothing"
		);
	}
}

#[test]
fn a_free_only_target_beyond_free_terms_is_not_available() {
	assert_eq!(
		route_plan(TOO_LONG, 0, Empty),
		Err(RouteError::NotAvailable { latest_funded_until: Some(LATEST) }),
		"never paid storage when the product allowed no payment, and it learns the furthest free end"
	);
}

#[test]
fn a_paid_target_goes_to_capacity_only_while_nothing_needs_moving() {
	assert_eq!(route_plan(TOO_LONG, 10, Empty), Ok(PlanRoute::Paid));
	assert_eq!(
		route_plan(TOO_LONG, 10, Written),
		Err(RouteError::NotAvailable { latest_funded_until: None }),
		"files on Levity cannot move to Capacity yet"
	);
}

#[test]
fn a_target_below_usage_is_refused_on_every_route() {
	for max_price in [0, 10] {
		assert_eq!(
			route_plan(Err(FreeTermsError::BelowUsage), max_price, Written),
			Err(RouteError::BelowUsage)
		);
	}
}
