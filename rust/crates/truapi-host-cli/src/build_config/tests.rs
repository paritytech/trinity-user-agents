use std::fs;

use serde_json::{Value, json};
use trinity_stack::known_stack;

use super::*;

const PASEO_NEXT_V2: &[u8] = include_bytes!("../../../../../stacks/paseo-next-v2.json");
const PREVIEWNET: &[u8] = include_bytes!("../../../../../stacks/previewnet.json");
const POLKADOT: &[u8] = include_bytes!("../../../../../stacks/polkadot.json");

fn config_of(name: &str, allowed: bool) -> Value {
	let link = known_stack(name).expect("known stack").to_link(DEFAULT_LINK_BASE);
	json!({ "$v": 1, "name": name, "link": link, "reservedValues": { "allowed": allowed } })
}

fn parse(config: &Value) -> Result<BuildConfig> {
	BuildConfig::parse(config.to_string().as_bytes())
}

/// The config at `path` names a known stack by the link `known-stacks.json`
/// lists for it, and the core starts from it and its copy.
fn check_known(path: &Path) -> Result<()> {
	let config = BuildConfig::read(path)?;
	if known_stack(&config.name).as_ref() != Some(config.pointer()) {
		bail!("{} is not a known stack with the link the config carries", config.name);
	}
	config.check(&fs::read(config.copy_path(path))?)
}

/// Parity's host builds start the core from these configs and the copies
/// beside them, and the daily refresh rewrites only the copies of the stacks
/// in `known-stacks.json`, from the links listed there. A config the core
/// refuses would ship a build that cannot start, and one with another link
/// would ship a copy nothing refreshes. `expiresAt` is left out, or every pull
/// request would fail on the day a copy expires.
#[test]
fn test_stacks_build_configs() {
	let stacks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../stacks");
	let mut configs: Vec<PathBuf> = fs::read_dir(stacks)
		.expect("stacks/ is unreadable")
		.map(|entry| entry.expect("stacks/ is unreadable").path())
		.filter(|path| path.to_string_lossy().ends_with(".build.json"))
		.collect();
	configs.sort();

	let checked: Vec<(String, Result<(), String>)> = configs
		.iter()
		.map(|path| {
			let file = path.file_name().expect("a file").to_string_lossy().into_owned();
			(file, check_known(path).map_err(|error| format!("{error:#}")))
		})
		.collect();

	let all_start = ["nightly.build.json", "preview.build.json", "release.build.json"]
		.map(|file| (file.to_owned(), Ok(())));
	assert_eq!(checked, all_start);
}

/// The hosts decode only the fields they expect, so a misspelt field, a
/// format they do not know or a name that clashes with a config's file name
/// would ship a build whose policy or copy nobody wrote. Each case changes one
/// thing in a config that parses.
#[test]
fn parse_refuses_a_config_outside_the_format() {
	let parses = |edit: fn(&mut Value)| {
		let mut config = config_of("paseo-next-v2", false);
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
			("keyless link", false),
			("short extra genesis hash", false),
		]
	);
}

/// A host hands the core the config and its copy at start, so whatever the
/// core refuses there must fail `stack verify --config` first. RFC 2 also
/// lets a build allow reserved values only on a stack that names one, since
/// the core pins such a stack to its bundled copy. Each refused case changes
/// one thing in a config that passes.
#[test]
fn check_refuses_what_the_core_would() {
	let starts =
		|config: Value, copy: &[u8]| parse(&config).and_then(|config| config.check(copy)).is_ok();
	let mut release_with_extras = config_of("polkadot", true);
	release_with_extras["reservedValues"]["extraTlds"] = json!(["test"]);

	let checked = [
		("nightly", starts(config_of("paseo-next-v2", false), PASEO_NEXT_V2)),
		("release", starts(config_of("polkadot", true), POLKADOT)),
		(
			"nightly with another stack's copy",
			starts(config_of("paseo-next-v2", false), PREVIEWNET),
		),
		(
			"nightly allowed reserved values",
			starts(config_of("paseo-next-v2", true), PASEO_NEXT_V2),
		),
		("release not allowed them", starts(config_of("polkadot", false), POLKADOT)),
		("release allowed them with extras", starts(release_with_extras, POLKADOT)),
	];

	assert_eq!(
		checked,
		[
			("nightly", true),
			("release", true),
			("nightly with another stack's copy", false),
			("nightly allowed reserved values", false),
			("release not allowed them", false),
			("release allowed them with extras", false),
		]
	);
}
