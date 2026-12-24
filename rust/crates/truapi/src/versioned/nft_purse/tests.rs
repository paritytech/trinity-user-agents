use super::HostNftPurseObserveOperationStatusItem;
use crate::{
	v01, v03,
	versioned::{FromLatest, IntoLatest},
};

fn reference() -> v01::NftPurseClearingReference {
	v01::NftPurseClearingReference { root: [0; 32], leaves: Vec::new() }
}

fn incomplete_with_reason(reason: v03::NftPurseFailureReason) -> v03::NftPurseStatus {
	let failed = vec![v03::NftPurseFailedItem { key: v01::NftPurseItemKey([1; 32]), reason }];
	v03::NftPurseStatus::Incomplete { cleared: Vec::new(), failed, reference: reference() }
}

/// A v0.3 product learns why an item failed.
#[test]
fn a_v3_product_gets_the_reason_each_item_failed() {
	let status = incomplete_with_reason(v03::NftPurseFailureReason::MovedByOtherParty);

	let item = HostNftPurseObserveOperationStatusItem::from_latest(status.clone(), 3);

	assert_eq!(item, HostNftPurseObserveOperationStatusItem::V3(status));
}

/// An older product reads the status it always read, with the failed items'
/// keys alone.
#[test]
fn an_older_product_gets_the_failed_keys_alone() {
	let status = incomplete_with_reason(v03::NftPurseFailureReason::MovedByOtherParty);

	let item = HostNftPurseObserveOperationStatusItem::from_latest(status, 2);

	let failed = vec![v01::NftPurseItemKey([1; 32])];
	let expected =
		v01::NftPurseStatus::Incomplete { cleared: Vec::new(), failed, reference: reference() };
	assert_eq!(item, HostNftPurseObserveOperationStatusItem::V2(expected));
}

/// A status in the old shape says nothing about why an item failed.
#[test]
fn an_old_status_upgrades_with_reasons_unknown() {
	let failed = vec![v01::NftPurseItemKey([1; 32])];
	let old =
		v01::NftPurseStatus::Incomplete { cleared: Vec::new(), failed, reference: reference() };

	let latest = HostNftPurseObserveOperationStatusItem::V1(old).into_latest();

	assert_eq!(latest, incomplete_with_reason(v03::NftPurseFailureReason::Other));
}
