use std::fs;

use serde_json::{Value, json};
use trinity_stack::known_stack;

use super::*;

const PASEO_NEXT_V2: &[u8] = include_bytes!("../../../../../stacks/paseo-next-v2.json");
const PREVIEWNET: &[u8] = include_bytes!("../../../../../stacks/previewnet.json");
const POLKADOT: &[u8] = include_bytes!("../../../../../stacks/polkadot.json");

fn config_of(name: &str, reserved_values: Value) -> Value {
	let link = known_stack(name).expect("known stack").to_link(DEFAULT_LINK_BASE);
	json!({ "$v": 1, "name": name, "link": link, "reservedValues": reserved_values })
}

fn parse(config: &Value) -> Result<BuildConfig> {
	BuildConfig::parse(config.to_string().as_bytes())
}

/// The stack the config at `path` names, once it passes [`BuildConfig::check`]
/// with its copy and carries the link `known-stacks.json` lists for that stack.
fn check_known(path: &Path) -> Result<String> {
	let config = BuildConfig::read(path)?;
	if known_stack(&config.name).as_ref() != Some(config.pointer()) {
		bail!("{} is not a known stack with the link the config carries", config.name);
	}
	config.check(&fs::read(config.copy_path(path))?)?;
	Ok(config.name)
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

/// The hosts decode only the fields they expect, so a misspelt field, a
/// format they do not know or a name that clashes with a config's file name
/// would ship a build whose policy or copy nobody wrote. Each case changes one
/// thing in a config that parses.
#[test]
fn parse_refuses_a_config_outside_the_format() {
	let parses = |edit: fn(&mut Value)| {
		let mut config = config_of("paseo-next-v2", json!({ "allowed": false }));
		edit(&mut config);
		parse(&config).is_ok()
	};

	let parsed = [
		("as written", parses(|_| {})),
		(
			"with extra values",
			parses(|config| {
				config["reservedValues"]["extraGenesisHashes"] =
					json!([format!("0x{}", "ab".repeat(32))]);
				config["reservedValues"]["extraTlds"] = json!(["test"]);
			}),
		),
		(
			"misspelt policy field",
			parses(|config| config["reservedValues"]["extraTLDs"] = json!(["test"])),
		),
		("unknown field", parses(|config| config["stacks"] = json!([]))),
		("version 2", parses(|config| config["$v"] = json!(2))),
		(
			"no policy",
			parses(|config| drop(config.as_object_mut().unwrap().remove("reservedValues"))),
		),
		("dot in name", parses(|config| config["name"] = json!("stack.build"))),
		("capital in name", parses(|config| config["name"] = json!("Paseo"))),
		("path in name", parses(|config| config["name"] = json!("../polkadot"))),
		(
			"keyless link",
			parses(|config| {
				config["link"] =
					json!("polkadotapp://stack?url=https%3A%2F%2Fstack.example%2Fs.json");
			}),
		),
		(
			"short extra genesis hash",
			parses(|config| {
				config["reservedValues"]["extraGenesisHashes"] = json!(["0x1234"]);
			}),
		),
		(
			"extra genesis hash without 0x",
			parses(|config| {
				config["reservedValues"]["extraGenesisHashes"] = json!(["ab".repeat(32)]);
			}),
		),
	];

	assert_eq!(
		parsed,
		[
			("as written", true),
			("with extra values", true),
			("misspelt policy field", false),
			("unknown field", false),
			("version 2", false),
			("no policy", false),
			("dot in name", false),
			("capital in name", false),
			("path in name", false),
			("keyless link", false),
			("short extra genesis hash", false),
			("extra genesis hash without 0x", false),
		]
	);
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
		|config: Value, copy: &[u8]| parse(&config).and_then(|config| config.check(copy)).is_ok();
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
