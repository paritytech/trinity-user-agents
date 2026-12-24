use super::*;

#[test]
fn each_collection_names_its_own_pgas_claim_constant() {
	// Asset Hub declares a separate claim budget per collection, so a full
	// person must not be scanned against the light one's share.
	assert_eq!(
		PersonhoodCollection::People.pgas_claims_per_period_constant(),
		"MaxClaimsPerPeriodPerPerson",
	);
	assert_eq!(
		PersonhoodCollection::LitePeople.pgas_claims_per_period_constant(),
		"MaxClaimsPerPeriodPerLitePerson",
	);
	assert_ne!(
		PersonhoodCollection::People.pgas_claims_per_period_constant(),
		PersonhoodCollection::LitePeople.pgas_claims_per_period_constant(),
	);
}

#[test]
fn each_collection_names_its_own_slot_view() {
	assert_eq!(
		PersonhoodCollection::People.slots_per_period_view(),
		"get_stmt_store_slots_per_period",
	);
	assert_eq!(
		PersonhoodCollection::LitePeople.slots_per_period_view(),
		"get_lite_stmt_store_slots_per_period",
	);
}
