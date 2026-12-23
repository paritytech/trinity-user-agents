use std::{
	fs,
	path::{Path, PathBuf},
};

use anyhow::bail;
use serde_json::{Value, json};
use trinity_stack::{DEFAULT_LINK_BASE, known_stack};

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

/// The stack the config at `path` names, once it passes [`check`] with its
/// copy and carries the link `known-stacks.json` lists for that stack.
fn check_known(path: &Path) -> Result<String> {
	let config = read(path)?;
	let name = config.name();
	if known_stack(name).as_ref() != Some(config.pointer()) {
		bail!("{name} is not a known stack with the link the config carries");
	}
	check(&config, &fs::read(path.with_file_name(config.descriptor_file_name()))?)?;
	Ok(name.to_owned())
}

/// Each of Parity's configs has to pass the check a build runs, and name the
/// stack its build already runs. The daily refresh rewrites the copies from
/// the links in `known-stacks.json`, and a config repeats its stack's link, so
/// the two must not drift apart: a build would then fetch newer copies from
/// another URL than the one its copy came from. `expiresAt` is left out, or
/// every pull request would fail on the day a copy expires.
#[test]
fn test_stacks_build_configs() {
	let stacks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../stacks");
	let mut configs: Vec<PathBuf> = fs::read_dir(stacks)
		.expect("stacks/ is unreadable")
		.map(|entry| entry.expect("stacks/ is unreadable").path())
		.filter(|path| path.to_string_lossy().ends_with(".build.json"))
		.collect();
	configs.sort();

	let checked: Vec<(String, Result<String, String>)> = configs
		.iter()
		.map(|path| {
			let file = path.file_name().expect("a file").to_string_lossy().into_owned();
			(file, check_known(path).map_err(|error| format!("{error:#}")))
		})
		.collect();

	let expected = [
		("nightly.build.json", "paseo-next-v2"),
		("preview.build.json", "previewnet"),
		("release.build.json", "polkadot"),
	]
	.map(|(file, stack)| (file.to_owned(), Ok(stack.to_owned())));
	assert_eq!(checked, expected);
}

/// A config and copy the core would refuse together must fail before a build
/// ships them, and so must extra values that reserve the stack's own TLD or
/// genesis hash, which RFC 2 lets a build add. A stack that names no reserved
/// value is refused the permission too: the core would pin it to its bundled
/// copy, so a testnet would no longer follow a wipe. Each refused case
/// changes one thing in a config that passes.
#[test]
fn check_refuses_a_config_a_build_should_not_ship() {
	let starts =
		|config: Value, copy: &[u8]| parse(&config).and_then(|config| check(&config, copy)).is_ok();
	let paseo_pointer = known_stack("paseo-next-v2").expect("known stack");
	let paseo = trinity_stack::open(PASEO_NEXT_V2, &paseo_pointer).expect("copy verifies");
	let asset_hub = paseo.descriptor.chain("AssetHub").expect("paseo has Asset Hub").genesis();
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
