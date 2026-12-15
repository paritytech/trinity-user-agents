use std::collections::BTreeMap;

use serde_json::json;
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

/// The payment asset of `descriptor` on the stack `stack_id`, whose build
/// config gives its chains `chain_ids`, paid in on People.
fn payment_asset(
	stack_id: &str,
	descriptor: &Descriptor,
	chain_ids: &BTreeMap<String, String>,
) -> Option<PaymentAsset> {
	let chains = HostChain::of_stack(stack_id, descriptor, chain_ids);
	PaymentAsset::of_stack(stack_id, descriptor, &chains, "People")
}

fn kept(chain_id: &str, asset_id: u32) -> KeptAsset {
	KeptAsset { chain_id: chain_id.to_owned(), asset_id }
}

/// The asset of the test descriptor, kept as `paid` and `issued`.
fn asset(paid: KeptAsset, issued: KeptAsset) -> PaymentAsset {
	PaymentAsset { paid, issued, pallet: "Assets".to_owned(), id: 50_000_413, issuer_para_id: 1000 }
}

fn facts() -> PaymentAssetFacts {
	PaymentAssetFacts {
		pallet_index: 50,
		symbol: "pUSD".to_owned(),
		decimals: 6,
		sufficient_where_issued: true,
		sufficient_where_paid: false,
	}
}

/// The apps store payments and balances under the ids their chain config
/// gives the asset, so a stack they ship with keeps those ids: 3 on Asset
/// Hub, and 1 on People, or 65 on previewnet's. Any other stack takes the
/// same ids on chains of its own.
#[test]
fn the_asset_keeps_the_ids_the_apps_stored_it_under() {
	let descriptor = descriptor(|_| {});
	let stack_id = |name: &str| known_stack(name).expect("a known stack").stack_id();
	let app_ids = |people: &str, asset_hub: &str| {
		BTreeMap::from([
			("People".to_owned(), people.to_owned()),
			("AssetHub".to_owned(), asset_hub.to_owned()),
		])
	};

	assert_eq!(
		[
			payment_asset(
				&stack_id("previewnet"),
				&descriptor,
				&app_ids("preview-people", "preview-ah"),
			),
			payment_asset(
				&stack_id("polkadot"),
				&descriptor,
				&app_ids("release-people", "release-ah")
			),
			payment_asset("other", &descriptor, &BTreeMap::new()),
		],
		[
			Some(asset(kept("preview-people", 65), kept("preview-ah", 3))),
			Some(asset(kept("release-people", 1), kept("release-ah", 3))),
			Some(asset(kept("other/People", 1), kept("other/AssetHub", 3))),
		]
	);
}

/// The copy a host pays in is keyed by a location naming the issuing chain's
/// para id, so without one there is nothing to pay in. An asset issued on the
/// chain that runs Coinage has no such copy, which this type does not
/// describe.
#[test]
fn no_asset_is_described_without_a_copy_to_pay_in() {
	let without_assets = descriptor(|descriptor| descriptor.assets = None);
	let issued_on_people = descriptor(|descriptor| {
		descriptor.assets.as_mut().expect("the test descriptor names assets")[0].chain =
			"People".to_owned();
	});
	let without_para_id = descriptor(|descriptor| {
		descriptor.chains.iter_mut().for_each(|chain| chain.para_id = None);
	});

	assert_eq!(
		[
			payment_asset("other", &without_assets, &BTreeMap::new()),
			payment_asset("other", &issued_on_people, &BTreeMap::new()),
			payment_asset("other", &without_para_id, &BTreeMap::new()),
		],
		[None, None, None]
	);
}

/// People keys its copy of the asset by this location, so these bytes are
/// what the live chains hold the copy under: Paseo Next's pUSD from Asset Hub
/// 1500, and Polkadot's 7873 from Asset Hub 1000, both in pallet 50.
#[test]
fn the_location_is_the_key_the_chains_hold_the_copy_under() {
	let paseo_next = PaymentAsset { issuer_para_id: 1500, ..asset(kept("p", 1), kept("i", 3)) };
	let polkadot = PaymentAsset { id: 7873, ..asset(kept("p", 1), kept("i", 3)) };

	assert_eq!(
		[paseo_next.location(50).to_string(), polkadot.location(50).to_string()],
		["0x010300711704320576c8eb0b", "0x010300a10f043205057b"]
	);
}

/// The chains decide what names the asset and how its amounts read: a config
/// that names another asset or the wrong decimals sends payments to the wrong
/// asset or shows amounts off by orders of magnitude. How the app shows the
/// asset, and every other asset and chain, stay as the config has them.
#[test]
fn the_asset_takes_what_the_chains_say_and_keeps_how_the_app_shows_it() {
	let mut config: Vec<Map<String, Value>> = serde_json::from_value(json!([
		{
			"chainId": "nightly-ah",
			"assets": [
				{ "assetId": 0, "symbol": "PAS", "precision": 12, "type": "native" },
				{
					"assetId": 3,
					"symbol": "pUSD",
					"precision": 18,
					"name": "Digital dollar",
					"type": "statemine",
					"typeExtras": { "assetId": "50000413", "isSufficient": true, "other": 1 },
				},
			],
		},
		{
			"chainId": "nightly-people",
			"assets": [{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"icon": "https://icons.test.invalid/pusd.svg",
				"type": "statemine",
				"typeExtras": { "assetId": "0x0102", "palletName": "Assets", "isSufficient": true },
			}],
		},
		{ "chainId": "other", "assets": [{ "assetId": 3, "symbol": "OTH", "precision": 10 }] },
	]))
	.expect("a chain list");
	let asset = asset(kept("nightly-people", 1), kept("nightly-ah", 3));

	asset.write_into(&mut config, &facts());

	let expected = json!([
		{
			"chainId": "nightly-ah",
			"assets": [
				{ "assetId": 0, "symbol": "PAS", "precision": 12, "type": "native" },
				{
					"assetId": 3,
					"symbol": "pUSD",
					"precision": 6,
					"name": "Digital dollar",
					"type": "statemine",
					"typeExtras": {
						"assetId": "50000413",
						"palletName": "Assets",
						"isSufficient": true,
						"other": 1,
					},
				},
			],
		},
		{
			"chainId": "nightly-people",
			"assets": [{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"icon": "https://icons.test.invalid/pusd.svg",
				"type": "statemine",
				"typeExtras": {
					"assetId": "0x010300a10f04320576c8eb0b",
					"palletName": "Assets",
					"isSufficient": false,
				},
			}],
		},
		{ "chainId": "other", "assets": [{ "assetId": 3, "symbol": "OTH", "precision": 10 }] },
	]);
	assert_eq!(Value::from(config), expected);
}

/// Without the asset under its kept id the app has nothing to pay in, so a
/// chain's entry that lacks it gets it. A chain the config has no entry for
/// gets none, since the app would not reach it.
#[test]
fn an_entry_without_the_asset_gets_it() {
	let mut config: Vec<Map<String, Value>> = serde_json::from_value(json!([
		{ "chainId": "nightly-people", "assets": [{ "assetId": 0, "symbol": "PAS", "precision": 10 }] },
	]))
	.expect("a chain list");
	let asset = asset(kept("nightly-people", 1), kept("nightly-ah", 3));

	asset.write_into(&mut config, &facts());

	let expected = json!([{
		"chainId": "nightly-people",
		"assets": [
			{ "assetId": 0, "symbol": "PAS", "precision": 10 },
			{
				"assetId": 1,
				"symbol": "pUSD",
				"precision": 6,
				"type": "statemine",
				"typeExtras": {
					"assetId": "0x010300a10f04320576c8eb0b",
					"palletName": "Assets",
					"isSufficient": false,
				},
			},
		],
	}]);
	assert_eq!(Value::from(config), expected);
}
