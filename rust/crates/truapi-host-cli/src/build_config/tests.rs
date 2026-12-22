use std::{
	collections::BTreeMap,
	fs,
	path::{Path, PathBuf},
};

use anyhow::bail;
use serde_json::{Value, json};
use trinity_stack::{DEFAULT_LINK_BASE, Pointer, known_stack};
use truapi::platform::BundledChainFacts;

use super::*;

const PASEO_NEXT_V2: &[u8] = include_bytes!("../../../../../stacks/paseo-next-v2.json");
const PREVIEWNET: &[u8] = include_bytes!("../../../../../stacks/previewnet.json");
const POLKADOT: &[u8] = include_bytes!("../../../../../stacks/polkadot.json");

fn config_of(name: &str, reserved_values: Value) -> Value {
	let link = known_stack(name).expect("known stack").to_link(DEFAULT_LINK_BASE);
	json!({ "$v": 1, "name": name, "link": link, "reservedValues": reserved_values })
}

fn parse(config: &Value) -> Result<BuildConfig> {
	Ok(BuildConfig::parse(config.to_string().as_bytes())?)
}

/// What a config in `stacks/` names, once it passes the checks.
#[derive(Debug, PartialEq)]
struct Known {
	stack: String,
	accepts_imports: bool,
	chain_ids: BTreeMap<String, String>,
	payment_asset_ids: BTreeMap<String, u32>,
}

/// What the config at `path` names, once it passes [`check`] with its copy and
/// carries the link `known-stacks.json` lists for that stack.
fn check_known(path: &Path) -> Result<Known> {
	let config = read(path)?;
	let name = config.name();
	if known_stack(name).as_ref() != Some(config.pointer()) {
		bail!("{name} is not a known stack with the link the config carries");
	}
	check(&config, &fs::read(path.with_file_name(config.descriptor_file_name()))?)?;
	let app_ids = config.app_ids();
	let another_stack = Pointer::new("https://another.test.invalid/stack.json", None)?;
	let another_link = another_stack.to_link(DEFAULT_LINK_BASE);
	Ok(Known {
		stack: name.to_owned(),
		accepts_imports: config.imported_pointer(Some(&another_link)).is_ok(),
		chain_ids: app_ids.chains().clone(),
		payment_asset_ids: app_ids.payment_asset().clone(),
	})
}

/// Every host build config in `stacks/`, by name.
fn committed_configs() -> Vec<PathBuf> {
	let stacks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../stacks");
	let mut configs: Vec<PathBuf> = fs::read_dir(stacks)
		.expect("stacks/ is unreadable")
		.map(|entry| entry.expect("stacks/ is unreadable").path())
		.filter(|path| path.to_string_lossy().ends_with(".build.json"))
		.collect();
	configs.sort();
	configs
}

/// Each of Parity's configs has to pass the check a build runs, and name the
/// stack its build already runs. The daily refresh rewrites the copies from
/// the links in `known-stacks.json`, and a config repeats its stack's link, so
/// the two must not drift apart: a build would then fetch newer copies from
/// another URL than the one its copy came from. Each config also keeps the
/// chain ids its apps already store data under, which `KnownChainId` in the
/// iOS app and `ChainIds` in the Android app name, and the ids the apps keep
/// the payment asset under in those chains' entries, which `SupportedAssets`
/// in the iOS app names. Only the testnet builds accept imported stacks: a
/// release build holds production seeds, and an imported stack's publisher
/// decides what its trusted products are. `expiresAt` is left out, or every
/// pull request would fail on the day a copy expires.
#[test]
fn test_stacks_build_configs() {
	let checked: Vec<(String, Result<Known, String>)> = committed_configs()
		.iter()
		.map(|path| {
			let file = path.file_name().expect("a file").to_string_lossy().into_owned();
			(file, check_known(path).map_err(|error| format!("{error:#}")))
		})
		.collect();

	let chain_ids = |ids: [(&str, &str); 4]| -> BTreeMap<String, String> {
		ids.into_iter().map(|(role, id)| (role.to_owned(), id.to_owned())).collect()
	};
	let payment_asset_ids = |people: u32| -> BTreeMap<String, u32> {
		BTreeMap::from([("AssetHub".to_owned(), 3), ("People".to_owned(), people)])
	};
	let expected = [
		(
			"nightly.build.json",
			"paseo-next-v2",
			true,
			chain_ids([
				("Relay", "nightly-relay"),
				("AssetHub", "nightly-ah"),
				("People", "nightly-people"),
				("Bulletin", "nightly-bulletin"),
			]),
			payment_asset_ids(1),
		),
		(
			"preview.build.json",
			"previewnet",
			true,
			chain_ids([
				("Relay", "preview-relay"),
				("AssetHub", "preview-ah"),
				("People", "preview-people"),
				("Bulletin", "preview-bulletin"),
			]),
			payment_asset_ids(65),
		),
		(
			"release.build.json",
			"polkadot",
			false,
			chain_ids([
				("Relay", "release-relay"),
				("AssetHub", "release-ah"),
				("People", "release-people"),
				("Bulletin", "release-bulletin"),
			]),
			payment_asset_ids(1),
		),
	]
	.map(|(file, stack, accepts_imports, chain_ids, payment_asset_ids)| {
		let stack = stack.to_owned();
		(file.to_owned(), Ok(Known { stack, accepts_imports, chain_ids, payment_asset_ids }))
	});
	assert_eq!(checked, expected);
}

/// Until the core has read the chains, a new install of Parity's apps shows
/// balances, addresses and the payment asset from these files alone, so each
/// has to describe every chain the apps keep and the payment asset on both of
/// its chains.
#[test]
fn test_stacks_chain_facts() {
	for path in committed_configs() {
		let config = read(&path).expect("a build config");
		let copy = fs::read(path.with_file_name(config.descriptor_file_name())).expect("its copy");
		let services = launch_services(&config, &copy).expect("an app launches with the copy");
		let file = path.with_file_name("chain-facts").join(format!("{}.json", config.name()));
		let file = fs::read(file).unwrap_or_else(|error| {
			panic!(
				"{} has no chain facts, which `truapi-host stack chain-facts` writes: {error}",
				path.display()
			)
		});
		let bundled = BundledChainFacts::parse(&file);
		let facts = bundled.expect("the facts file parses").facts_of(&services);

		let undescribed: Vec<&String> = config
			.app_ids()
			.chains()
			.values()
			.filter(|chain_id| {
				facts.get(*chain_id).is_none_or(|chain| {
					chain.native_token.is_none() || chain.address_prefix.is_none()
				})
			})
			.collect();
		let paying_chains = facts.values().filter(|chain| chain.payment_asset.is_some()).count();
		assert_eq!((undescribed, paying_chains), (Vec::new(), 2), "{}", path.display());
	}
}

/// A config and copy the core would refuse together must fail before a build
/// ships them, and so must extra values that reserve the stack's own TLD or
/// genesis hash, which RFC 2 lets a build add. A stack that names no reserved
/// value is refused the permission too: the core would pin it to its bundled
/// copy, so a testnet would no longer follow a wipe. A role in `chainIds` or
/// `paymentAssetIds` that the copy has no chain for is refused as well, since
/// the chain it meant would lose the id the app keeps its data or the
/// payment asset under. Payment asset ids that leave out one of the asset's
/// two chains are refused too: the core would then give the app no payment
/// asset at all. Each refused case changes one thing in a config that passes.
#[test]
fn check_refuses_a_config_a_build_should_not_ship() {
	let starts =
		|config: Value, copy: &[u8]| parse(&config).and_then(|config| check(&config, copy)).is_ok();
	let paseo_pointer = known_stack("paseo-next-v2").expect("known stack");
	let paseo = trinity_stack::open(PASEO_NEXT_V2, &paseo_pointer).expect("copy verifies");
	let asset_hub = paseo.descriptor.chain("AssetHub").expect("paseo has Asset Hub").genesis();
	let with = |field: &str, ids: Value| {
		let mut config = config_of("paseo-next-v2", json!({ "allowed": false }));
		config[field] = ids;
		config
	};
	let reserving_asset_hub = json!({ "allowed": false, "extraGenesisHashes": [format!("0x{}", hex::encode(asset_hub))] });
	let checked = [
		("nightly", starts(config_of("paseo-next-v2", json!({ "allowed": false })), PASEO_NEXT_V2)),
		("release", starts(config_of("polkadot", json!({ "allowed": true })), POLKADOT)),
		(
			"nightly with another stack's copy",
			starts(config_of("paseo-next-v2", json!({ "allowed": false })), PREVIEWNET),
		),
		(
			"nightly reserving its own TLD",
			starts(
				config_of("paseo-next-v2", json!({ "allowed": false, "extraTlds": ["paseo"] })),
				PASEO_NEXT_V2,
			),
		),
		(
			"nightly reserving its Asset Hub",
			starts(config_of("paseo-next-v2", reserving_asset_hub), PASEO_NEXT_V2),
		),
		(
			"nightly allowed reserved values",
			starts(config_of("paseo-next-v2", json!({ "allowed": true })), PASEO_NEXT_V2),
		),
		(
			"release not allowed them",
			starts(config_of("polkadot", json!({ "allowed": false })), POLKADOT),
		),
		(
			"release allowed them with extras",
			starts(
				config_of("polkadot", json!({ "allowed": true, "extraTlds": ["test"] })),
				POLKADOT,
			),
		),
		(
			"nightly with chain ids",
			starts(
				with("chainIds", json!({ "People": "nightly-people", "Relay": "nightly-relay" })),
				PASEO_NEXT_V2,
			),
		),
		(
			"nightly with a misspelt role",
			starts(with("chainIds", json!({ "people": "nightly-people" })), PASEO_NEXT_V2),
		),
		(
			"nightly with payment asset ids",
			starts(with("paymentAssetIds", json!({ "AssetHub": 3, "People": 1 })), PASEO_NEXT_V2),
		),
		(
			"nightly with a misspelt payment asset role",
			starts(with("paymentAssetIds", json!({ "people": 1 })), PASEO_NEXT_V2),
		),
		(
			"nightly with one payment asset role",
			starts(with("paymentAssetIds", json!({ "People": 1 })), PASEO_NEXT_V2),
		),
	];

	assert_eq!(
		checked,
		[
			("nightly", true),
			("release", true),
			("nightly with another stack's copy", false),
			("nightly reserving its own TLD", false),
			("nightly reserving its Asset Hub", false),
			("nightly allowed reserved values", false),
			("release not allowed them", false),
			("release allowed them with extras", false),
			("nightly with chain ids", true),
			("nightly with a misspelt role", false),
			("nightly with payment asset ids", true),
			("nightly with a misspelt payment asset role", false),
			("nightly with one payment asset role", false),
		]
	);
}

/// An app built with a copy that lacks one of its launch services stops at
/// launch on a fresh install, so the check refuses that copy before a build
/// ships it. The copy is unsigned so the test can remove the Coinage instance
/// from previewnet's descriptor; with the instance kept, the same copy passes.
#[test]
fn check_refuses_a_copy_an_app_cannot_launch_with() {
	let previewnet = known_stack("previewnet").expect("known stack");
	let descriptor =
		trinity_stack::open(PREVIEWNET, &previewnet).expect("copy verifies").descriptor;
	let complete = serde_json::to_value(&descriptor).expect("a descriptor is JSON");
	let mut without_coinage = complete.clone();
	without_coinage
		.as_object_mut()
		.expect("a descriptor is an object")
		.remove("coinage");
	let config = parse(&json!({
		"$v": 1,
		"name": "unsigned",
		"link": "polkadotapp://stack?url=https%3A%2F%2Fstack.example%2Fstack.json",
		"reservedValues": { "allowed": false },
	}))
	.expect("the config parses");
	let checked = |copy: &Value| {
		let bytes = serde_json::to_vec(copy).expect("JSON serialises");
		check(&config, &bytes).map_err(|error| format!("{error:#}"))
	};

	assert_eq!(
		(checked(&complete), checked(&without_coinage)),
		(
			Ok(()),
			Err("a native app built with unsigned.json would stop at launch: stack descriptor \
			     names no coinage instance"
				.to_owned())
		)
	);
}
