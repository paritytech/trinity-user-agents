use std::collections::BTreeMap;

use trinity_stack::Asset;

use super::*;
use crate::{
	stack::AppIds,
	test_support::{TEST_STACK_PEOPLE, published_test_descriptor},
};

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

/// The payment asset of `descriptor` on the stack `other`, whose build config
/// gives its chains `chain_ids` and the asset `asset_ids`, paid in on People.
fn payment_asset(
	descriptor: &Descriptor,
	chain_ids: &BTreeMap<String, String>,
	asset_ids: &BTreeMap<String, u32>,
) -> Option<PaymentAsset> {
	let app_ids = AppIds::try_new(chain_ids.clone(), BTreeMap::new()).expect("ids are distinct");
	let chains = HostChain::of_stack("other", descriptor, &app_ids);
	PaymentAsset::of_stack(descriptor, &chains, "People", asset_ids)
}

/// The ids the apps keep the asset under on Asset Hub and on People.
fn asset_ids(asset_hub: u32, people: u32) -> BTreeMap<String, u32> {
	BTreeMap::from([("AssetHub".to_owned(), asset_hub), ("People".to_owned(), people)])
}

fn kept(chain_id: &str, asset_id: u32) -> KeptAsset {
	KeptAsset { chain_id: chain_id.to_owned(), asset_id }
}

/// The asset of the test descriptor, kept as `paid` and `issued`.
fn asset(paid: KeptAsset, issued: KeptAsset) -> PaymentAsset {
	PaymentAsset { paid, issued, pallet: "Assets".to_owned(), id: 50_000_413, issuer_para_id: 1000 }
}

/// The apps store payments and balances under the ids their chain config
/// gives the asset, and those differ between builds: People keeps it under
/// 1, or 65 in the previewnet build. So the asset keeps the ids its build
/// config lists, on the chains as the build keeps them.
#[test]
fn the_asset_keeps_the_ids_its_build_config_lists() {
	let descriptor = descriptor(|_| {});
	let preview_chains = BTreeMap::from([
		("People".to_owned(), "preview-people".to_owned()),
		("AssetHub".to_owned(), "preview-ah".to_owned()),
	]);

	assert_eq!(
		[
			payment_asset(&descriptor, &preview_chains, &asset_ids(3, 65)),
			payment_asset(&descriptor, &BTreeMap::new(), &asset_ids(3, 1)),
		],
		[
			Some(asset(kept("preview-people", 65), kept("preview-ah", 3))),
			Some(asset(kept("other/People", 1), kept("other/AssetHub", 3))),
		]
	);
}

/// The copy a host pays in is keyed by a location naming the issuing chain's
/// para id, so without one there is nothing to pay in. An asset issued on the
/// chain that runs Coinage has no such copy, which this type does not
/// describe. Without an id from the build config for either chain, the core
/// would not know which of the app's assets is the payment asset.
#[test]
fn no_asset_is_described_without_a_copy_to_pay_in_or_ids_to_keep_it_under() {
	let paying = descriptor(|_| {});
	let without_assets = descriptor(|descriptor| descriptor.assets = None);
	let issued_on_people = descriptor(|descriptor| {
		descriptor.assets.as_mut().expect("the test descriptor names assets")[0].chain =
			"People".to_owned();
	});
	let without_para_id = descriptor(|descriptor| {
		descriptor.chains.iter_mut().for_each(|chain| chain.para_id = None);
	});
	let only_people = BTreeMap::from([("People".to_owned(), 1)]);
	let no_chains = BTreeMap::new();

	assert_eq!(
		[
			payment_asset(&without_assets, &no_chains, &asset_ids(3, 1)),
			payment_asset(&issued_on_people, &no_chains, &asset_ids(3, 1)),
			payment_asset(&without_para_id, &no_chains, &asset_ids(3, 1)),
			payment_asset(&paying, &no_chains, &only_people),
			payment_asset(&paying, &no_chains, &BTreeMap::new()),
		],
		[None, None, None, None, None]
	);
}
