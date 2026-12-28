use serde_json::{Value, json};

use super::*;
use crate::test_support::{test_stack_link, test_stack_pointer};

fn config() -> Value {
	json!({
		"$v": 1,
		"name": "paseo-next-v2",
		"link": test_stack_link(Some(&[0x11; 32])),
		"reservedValues": { "allowed": false },
	})
}

/// Which check refused the config, or `None` when it reads.
fn refusal(config: &Value) -> Option<&'static str> {
	let error = BuildConfig::parse(config.to_string().as_bytes()).err()?;
	Some(match error {
		BuildConfigError::Malformed(_) => "malformed",
		BuildConfigError::UnknownVersion { .. } => "unknown version",
		BuildConfigError::InvalidName { .. } => "invalid name",
		BuildConfigError::Link(_) => "not a link",
		BuildConfigError::SharedChainId { .. } => "shared chain id",
		BuildConfigError::NativeAssetId { .. } => "native asset id",
		BuildConfigError::InvalidGenesisHash { .. } => "invalid genesis hash",
	})
}

/// `stack verify --config` passes a config only once this reads it, so a
/// misspelt field that would drop part of the policy, or a name that is a
/// path or a config's own file name, has to be refused here. So does an id
/// two roles share: every host reads the config here, and its apps would
/// keep two chains under that id. A config in a newer format is refused for
/// its version rather than for a field it adds, so the error names the
/// version. Each case changes one thing in a config that reads.
#[test]
fn parse_refuses_a_config_outside_the_format() {
	let refused = |edit: fn(&mut Value)| {
		let mut edited = config();
		edit(&mut edited);
		refusal(&edited)
	};

	let refusals = [
		("as written", refused(|_| {})),
		(
			"with extra values",
			refused(|config| {
				config["reservedValues"]["extraGenesisHashes"] =
					json!([format!("0x{}", "ab".repeat(32))]);
				config["reservedValues"]["extraTlds"] = json!(["test"]);
			}),
		),
		(
			"with chain ids",
			refused(|config| config["chainIds"] = json!({ "People": "nightly-people" })),
		),
		("chain id not a string", refused(|config| config["chainIds"] = json!({ "People": 7 }))),
		("accepting imports", refused(|config| config["imports"] = json!(true))),
		("imports not a bool", refused(|config| config["imports"] = json!("yes"))),
		(
			"with payment asset ids",
			refused(|config| config["paymentAssetIds"] = json!({ "People": 65 })),
		),
		(
			"payment asset under the native token's id",
			refused(|config| config["paymentAssetIds"] = json!({ "AssetHub": 0, "People": 65 })),
		),
		(
			"payment asset id not a number",
			refused(|config| config["paymentAssetIds"] = json!({ "People": "65" })),
		),
		(
			"chain id two roles share",
			refused(|config| {
				config["chainIds"] =
					json!({ "People": "nightly-people", "Relay": "nightly-people" });
			}),
		),
		("not an object", refused(|config| *config = json!([]))),
		(
			"misspelt policy field",
			refused(|config| config["reservedValues"]["extraTLDs"] = json!(["test"])),
		),
		("unknown field", refused(|config| config["stacks"] = json!([]))),
		(
			"no policy",
			refused(|config| drop(config.as_object_mut().unwrap().remove("reservedValues"))),
		),
		("no version", refused(|config| drop(config.as_object_mut().unwrap().remove("$v")))),
		("version 2", refused(|config| config["$v"] = json!(2))),
		(
			"version 2 with a new field",
			refused(|config| {
				config["$v"] = json!(2);
				config["stacks"] = json!([]);
			}),
		),
		("dot in name", refused(|config| config["name"] = json!("stack.build"))),
		("capital in name", refused(|config| config["name"] = json!("Paseo"))),
		("path in name", refused(|config| config["name"] = json!("../polkadot"))),
		("keyless link", refused(|config| config["link"] = json!(test_stack_link(None)))),
		("not a link", refused(|config| config["link"] = json!("https://stack.example/s.json"))),
		(
			"short extra genesis hash",
			refused(|config| config["reservedValues"]["extraGenesisHashes"] = json!(["0x1234"])),
		),
		(
			"extra genesis hash without 0x",
			refused(|config| {
				config["reservedValues"]["extraGenesisHashes"] = json!(["ab".repeat(32)]);
			}),
		),
	];

	assert_eq!(
		refusals,
		[
			("as written", None),
			("with extra values", None),
			("with chain ids", None),
			("chain id not a string", Some("malformed")),
			("accepting imports", None),
			("imports not a bool", Some("malformed")),
			("with payment asset ids", None),
			("payment asset under the native token's id", Some("native asset id")),
			("payment asset id not a number", Some("malformed")),
			("chain id two roles share", Some("shared chain id")),
			("not an object", Some("malformed")),
			("misspelt policy field", Some("malformed")),
			("unknown field", Some("malformed")),
			("no policy", Some("malformed")),
			("no version", Some("malformed")),
			("version 2", Some("unknown version")),
			("version 2 with a new field", Some("unknown version")),
			("dot in name", Some("invalid name")),
			("capital in name", Some("invalid name")),
			("path in name", Some("invalid name")),
			("keyless link", None),
			("not a link", Some("not a link")),
			("short extra genesis hash", Some("invalid genesis hash")),
			("extra genesis hash without 0x", Some("invalid genesis hash")),
		]
	);
}

/// `stack verify --config` checks the copy the config names under the policy
/// it wrote, so the reader keeps every extra value and names `<name>.json`.
/// The apps keep their data under these chain ids and the payment asset under
/// these asset ids, so the reader keeps each one exactly as written.
#[test]
fn parse_reads_the_policy_and_names_the_copy() {
	let hash = [0xab; 32];
	let mut written = config();
	written["reservedValues"] = json!({
		"allowed": false,
		"extraGenesisHashes": [format!("0x{}", hex::encode(hash))],
		"extraTlds": ["test"],
	});
	written["chainIds"] = json!({ "People": "nightly-people", "Relay": "nightly-relay" });
	written["paymentAssetIds"] = json!({ "AssetHub": 3, "People": 65 });

	let read = BuildConfig::parse(written.to_string().as_bytes()).expect("config reads");

	let ReservedValuesPolicy { allowed, extra_genesis_hashes, extra_tlds } = read.reserved_values();
	let AppIds { chains, payment_asset, .. } = read.app_ids();
	assert_eq!(
		(
			read.descriptor_file_name(),
			*allowed,
			extra_genesis_hashes.clone(),
			extra_tlds.clone(),
			chains.clone(),
			payment_asset.clone(),
		),
		(
			"paseo-next-v2.json".to_owned(),
			false,
			vec![hash],
			vec!["test".to_owned()],
			BTreeMap::from([
				("People".to_owned(), "nightly-people".to_owned()),
				("Relay".to_owned(), "nightly-relay".to_owned()),
			]),
			BTreeMap::from([("AssetHub".to_owned(), 3), ("People".to_owned(), 65)]),
		)
	);
}

/// A build accepts imports only when its config says so, so a production build
/// whose config leaves the field out never runs a stack from someone else's
/// link.
#[test]
fn parse_reads_imports_as_false_unless_set() {
	let accepts = |imports: Option<bool>| {
		let mut written = config();
		if let Some(imports) = imports {
			written["imports"] = json!(imports);
		}
		BuildConfig::parse(written.to_string().as_bytes())
			.expect("config reads")
			.imported_pointer(Some(&test_stack_link(Some(&[0x22; 32]))))
			.is_ok()
	};

	assert_eq!([accepts(None), accepts(Some(false)), accepts(Some(true))], [false, false, true]);
}

/// The apps store a chain's data under its id, so no two chains may share one.
/// An unsigned stack's id is its URL and a role is any text, so joined with
/// `/` these two chains would get the same id.
#[test]
fn imported_chain_ids_tell_the_stack_from_the_role() {
	let app_ids = AppIds::default().for_imports();

	assert_ne!(
		app_ids.chain_id("https://a.test.invalid/x", "y/z"),
		app_ids.chain_id("https://a.test.invalid/x/y", "z")
	);
}

/// A link to the build's own stack opens it with no prompt in every build,
/// including release builds. A signed stack is the same stack under its key at
/// any URL, and an unsigned one is its URL. Any other link is an import, which
/// only a build that accepts imports runs.
#[test]
fn imported_pointer_reads_a_link_to_the_builds_own_stack_as_none() {
	let build = |link: String, imports: bool| {
		let mut written = config();
		written["link"] = json!(link);
		written["imports"] = json!(imports);
		BuildConfig::parse(written.to_string().as_bytes()).expect("config reads")
	};
	let key = [0x11; 32];
	let signed_elsewhere = Pointer::new(
		"https://mirror.test.invalid/stack.json",
		Some(&format!("0x{}", hex::encode(trinity_stack::public_key(&key)))),
	)
	.expect("test pointer is valid")
	.to_link(trinity_stack::DEFAULT_LINK_BASE);
	let other_key = [0x22; 32];
	let other = test_stack_link(Some(&other_key));
	let unsigned_elsewhere = Pointer::new("https://mirror.test.invalid/stack.json", None)
		.expect("test pointer is valid")
		.to_link(trinity_stack::DEFAULT_LINK_BASE);
	let stack_id = |imported: Result<Option<Pointer>, StackError>| {
		imported.map(|pointer| pointer.map(|pointer| pointer.stack_id()))
	};

	assert_eq!(
		[
			stack_id(
				build(test_stack_link(Some(&key)), false).imported_pointer(Some(&signed_elsewhere))
			),
			stack_id(
				build(test_stack_link(None), false).imported_pointer(Some(&test_stack_link(None)))
			),
			stack_id(
				build(test_stack_link(None), false).imported_pointer(Some(&unsigned_elsewhere))
			),
			stack_id(
				build(test_stack_link(None), true).imported_pointer(Some(&unsigned_elsewhere))
			),
			stack_id(build(test_stack_link(Some(&key)), false).imported_pointer(Some(&other))),
			stack_id(build(test_stack_link(Some(&key)), true).imported_pointer(Some(&other))),
			stack_id(build(test_stack_link(Some(&key)), true).imported_pointer(Some("not a link"))),
		],
		[
			Ok(None),
			Ok(None),
			Err(StackError::ImportsNotAccepted),
			Ok(Some(
				Pointer::from_link(&unsigned_elsewhere)
					.expect("test link is a stack link")
					.stack_id()
			)),
			Err(StackError::ImportsNotAccepted),
			Ok(Some(test_stack_pointer(Some(&other_key)).stack_id())),
			Err(StackError::Pointer(trinity_stack::Error::InvalidLink(
				"relative URL without a base".to_owned()
			))),
		]
	);
}
