use std::collections::BTreeMap;

use trinity_stack::Asset;

use super::*;
use crate::test_support::{TEST_STACK_PEOPLE, published_test_descriptor};

/// The test stack's descriptor, paying in asset 50000413 of Asset Hub's
/// `Assets` pallet once `edit` has changed it.
fn descriptor(edit: impl FnOnce(&mut Descriptor)) -> Descriptor {
	let mut descriptor: Descriptor =
		serde_json::from_value(published_test_descriptor(1, "first", TEST_STACK_PEOPLE))
			.expect("a test descriptor parses");
	descriptor.assets = Some(vec![Asset {
		role: "payment".to_owned(),
		chain: "AssetHub".to_owned(),
		pallet: "Assets".to_owned(),
		id: 50_000_413,
	}]);
	edit(&mut descriptor);
	descriptor
}

/// The payment asset of `descriptor`, paid in on People, where the build
/// config gives it the id in `asset_ids`.
fn payment_asset(
	descriptor: &Descriptor,
	asset_ids: &BTreeMap<String, u32>,
) -> Option<PaymentAsset> {
	PaymentAsset::of_stack(descriptor, "People", asset_ids)
}

/// The id the apps keep the asset under on People.
fn asset_ids(people: u32) -> BTreeMap<String, u32> {
	BTreeMap::from([("People".to_owned(), people)])
}

/// The asset of the test descriptor, kept as `asset_id` on People.
fn asset(asset_id: u32) -> PaymentAsset {
	PaymentAsset {
		chain: "People".to_owned(),
		asset_id,
		issuer_chain: "AssetHub".to_owned(),
		issuer_para_id: 1000,
		pallet: "Assets".to_owned(),
		id: 50_000_413,
	}
}

/// The apps store payments and balances under the asset's id on People, which
/// differs between builds: 1, or 65 in the previewnet build. So the asset
/// keeps the id its build config lists.
#[test]
fn the_asset_keeps_the_id_its_build_config_lists() {
	let descriptor = descriptor(|_| {});

	assert_eq!(
		[65, 1].map(|id| payment_asset(&descriptor, &asset_ids(id))),
		[Some(asset(65)), Some(asset(1))]
	);
}

/// The copy a host pays in is keyed by a location naming the issuing chain's
/// para id, so without one there is nothing to pay in. An asset issued on the
/// chain that runs Coinage has no such copy, which this type does not
/// describe. A stored copy may lack the chain the bundled copy runs Coinage
/// on, which leaves no chain to pay in on, and without an id from the build
/// config for that chain, the core would not know which of the app's assets
/// there is the payment asset.
#[test]
fn no_asset_is_described_without_a_copy_to_pay_in_or_an_id_to_keep_it_under() {
	let paying = descriptor(|_| {});
	let without_assets = descriptor(|descriptor| descriptor.assets = None);
	let issued_on_people = descriptor(|descriptor| {
		descriptor.assets.as_mut().expect("the test descriptor names assets")[0].chain =
			"People".to_owned();
	});
	let without_para_id = descriptor(|descriptor| {
		descriptor.chains.iter_mut().for_each(|chain| chain.para_id = None);
	});
	let only_asset_hub = BTreeMap::from([("AssetHub".to_owned(), 3)]);
	let without_people =
		descriptor(|descriptor| descriptor.chains.retain(|chain| chain.role != "People"));

	assert_eq!(
		[
			payment_asset(&without_assets, &asset_ids(1)),
			payment_asset(&issued_on_people, &asset_ids(1)),
			payment_asset(&without_para_id, &asset_ids(1)),
			payment_asset(&without_people, &asset_ids(1)),
			payment_asset(&paying, &only_asset_hub),
			payment_asset(&paying, &BTreeMap::new()),
		],
		[None, None, None, None, None, None]
	);
}
