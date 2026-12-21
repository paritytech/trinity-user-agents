use super::*;
use crate::stack::fixtures;

/// The nightly stack's chains, with HOP nodes.
fn nightly() -> StackServices {
	fixtures::services(
		vec![
			fixtures::chain("Relay", "nightly-relay", [0x01; 32], "first"),
			fixtures::chain("AssetHub", "nightly-ah", [0xcc; 32], "first"),
			fixtures::chain("People", "nightly-people", [0xa1; 32], "first"),
			fixtures::chain("Bulletin", "nightly-bulletin", [0xbb; 32], "first"),
		],
		vec!["wss://hop.test.invalid"],
	)
}

fn chain_config(services: &StackServices, config: Value) -> Value {
	let written = services
		.write_chain_config(&config.to_string(), &Kept::default())
		.expect("the config is a chain list");
	serde_json::from_str(&written).expect("the core writes JSON")
}

/// After a wipe the operator publishes new genesis hashes and endpoints in
/// the descriptor, and the app's config still names the old ones. The app
/// has to reach the chains its core runs, so everything that says which
/// chain an entry is and how to reach it comes from the stack. Each app
/// starts at a random endpoint, whatever strategy the config names, so the
/// apps on a stack spread over a chain's endpoints. What describes the app,
/// such as names, assets and options, stays the config's.
#[test]
fn a_stack_chain_takes_where_it_is_from_the_stack_and_how_it_looks_from_the_config() {
	let config = json!([
		{
			"chainId": "nightly-people",
			"name": "People",
			"parentId": "an-old-relay",
			"genesisHash": "a9a9",
			"nodes": [{ "url": "wss://old.test.invalid", "name": "Old" }],
			"nodeSelectionStrategy": "roundRobin",
			"addressPrefix": 0,
			"assets": [{ "assetId": 1, "symbol": "pUSD" }],
			"options": ["testnet"],
			"externalApi": { "hop": ["wss://old-hop.test.invalid"], "transactionHistory": [] },
		},
		{ "chainId": "nightly-bulletin", "name": "Bulletin", "addressPrefix": 0, "assets": [] },
		{ "chainId": "nightly-relay", "name": "Relay", "parentId": "x", "addressPrefix": 0, "assets": [] },
	]);

	assert_eq!(
		chain_config(&nightly(), config),
		json!([
			{
				"chainId": "nightly-people",
				"name": "People",
				"parentId": "nightly-relay",
				"genesisHash": hex::encode([0xa1; 32]),
				"nodes": [{
					"url": "wss://nightly-people.test.invalid",
					"name": "wss://nightly-people.test.invalid",
				}],
				"nodeSelectionStrategy": "uniform",
				"addressPrefix": 0,
				"assets": [{ "assetId": 1, "symbol": "pUSD" }],
				"options": ["testnet"],
				"externalApi": { "transactionHistory": [] },
			},
			{
				"chainId": "nightly-bulletin",
				"name": "Bulletin",
				"parentId": "nightly-relay",
				"genesisHash": hex::encode([0xbb; 32]),
				"nodes": [{
					"url": "wss://nightly-bulletin.test.invalid",
					"name": "wss://nightly-bulletin.test.invalid",
				}],
				"nodeSelectionStrategy": "uniform",
				"addressPrefix": 0,
				"assets": [],
				"externalApi": { "hop": ["wss://hop.test.invalid"] },
			},
			{
				"chainId": "nightly-relay",
				"name": "Relay",
				"genesisHash": hex::encode([0x01; 32]),
				"nodes": [{
					"url": "wss://nightly-relay.test.invalid",
					"name": "wss://nightly-relay.test.invalid",
				}],
				"nodeSelectionStrategy": "uniform",
				"addressPrefix": 0,
				"assets": [],
			},
		])
	);
}

/// A config can list a stack chain a second time under an id of its own,
/// such as its genesis hash, and the app would then show the chain twice.
/// A stack chain the config lists only by genesis hash keeps that entry,
/// since the app has no other entry for it. Chains outside the stack stay,
/// in their order, among them another stack's chains under the ids that
/// stack keeps, such as Polkadot's in a testnet build.
#[test]
fn a_stack_chain_is_listed_once_and_other_chains_stay() {
	let config = json!([
		{ "chainId": "hydration", "name": "Hydration" },
		{ "chainId": "release-people", "name": "Polkadot People" },
		{ "chainId": hex::encode([0xcc; 32]), "name": "Asset Hub by genesis" },
		{ "chainId": "asset-hub-copy", "genesisHash": format!("0x{}", hex::encode([0xcc; 32])) },
		{ "chainId": "people-by-genesis", "genesisHash": hex::encode([0xa1; 32]) },
		{ "chainId": "nightly-ah", "name": "Asset Hub" },
		{ "chainId": "polkadot", "genesisHash": "91b171bb" },
	]);

	let names: Vec<Value> = chain_config(&nightly(), config)
		.as_array()
		.expect("the core writes a list")
		.iter()
		.map(|entry| entry["chainId"].clone())
		.collect();
	assert_eq!(
		names,
		vec![
			json!("hydration"),
			json!("release-people"),
			json!("people-by-genesis"),
			json!("nightly-ah"),
			json!("polkadot"),
		]
	);
}

/// Each entry's `chainId` and `parentId`, in order.
fn parents(config: Value) -> Vec<(Value, Value)> {
	config
		.as_array()
		.expect("the core writes a list")
		.iter()
		.map(|entry| (entry["chainId"].clone(), entry["parentId"].clone()))
		.collect()
}

/// An app looks up a chain's parent by its id, as Android does for XCM. A
/// chain whose parent was dropped as a second entry for a stack chain names
/// the entry that stays.
#[test]
fn a_parent_dropped_as_a_second_entry_is_named_by_the_entry_that_stays() {
	let config = json!([
		{ "chainId": "nightly-relay" },
		{ "chainId": "relay-copy", "genesisHash": hex::encode([0x01; 32]) },
		{ "chainId": "hydration", "parentId": "relay-copy" },
		{ "chainId": "nightly-ah", "parentId": "relay-copy" },
		{ "chainId": "polkadot-ah", "parentId": "polkadot" },
	]);

	assert_eq!(
		parents(chain_config(&nightly(), config)),
		vec![
			(json!("nightly-relay"), Value::Null),
			(json!("hydration"), json!("nightly-relay")),
			(json!("nightly-ah"), json!("nightly-relay")),
			(json!("polkadot-ah"), json!("polkadot")),
		]
	);
}

/// When the config has no entry under the relay's id, a `parentId` with that
/// id would name no chain, so the stack's other chains keep the parent the
/// config gives them, such as the relay it lists by genesis hash.
#[test]
fn a_stack_chain_keeps_the_configs_parent_when_the_relay_has_no_entry() {
	let config = json!([
		{ "chainId": hex::encode([0x01; 32]), "name": "Relay by genesis" },
		{ "chainId": "nightly-ah", "parentId": hex::encode([0x01; 32]) },
		{ "chainId": "nightly-people" },
	]);

	assert_eq!(
		parents(chain_config(&nightly(), config)),
		vec![
			(json!(hex::encode([0x01; 32])), Value::Null),
			(json!("nightly-ah"), json!(hex::encode([0x01; 32]))),
			(json!("nightly-people"), Value::Null),
		]
	);
}

/// The HOP nodes a config lists serve the Bulletin chain of the network the
/// config was written for. A stack that publishes none leaves its Bulletin
/// chain with none, so the app does not use another network's.
#[test]
fn a_stack_without_hop_nodes_takes_the_configs_away() {
	let stack = fixtures::services(
		vec![
			fixtures::chain("Relay", "nightly-relay", [0x01; 32], "first"),
			fixtures::chain("Bulletin", "nightly-bulletin", [0xbb; 32], "first"),
		],
		Vec::new(),
	);
	let config = json!([{
		"chainId": "nightly-bulletin",
		"externalApi": { "hop": ["wss://other-hop.test.invalid"], "transactionHistory": [] },
	}]);

	assert_eq!(chain_config(&stack, config)[0]["externalApi"], json!({ "transactionHistory": [] }));
}

/// A build can run a stack outside the known ones, such as a fork that keeps
/// Polkadot's genesis hashes, and its chains then take ids of their own. The
/// build's config still lists those chains under the ids it always had, so
/// the wallet has to keep reaching them.
#[test]
fn a_stack_without_kept_ids_keeps_the_chains_its_config_lists_by_genesis_hash() {
	let fork = fixtures::services(
		vec![
			fixtures::chain("AssetHub", "fork/AssetHub", [0xcc; 32], "first"),
			fixtures::chain("People", "fork/People", [0xa1; 32], "first"),
		],
		Vec::new(),
	);
	let config = json!([
		{ "chainId": "release-ah", "genesisHash": format!("0x{}", hex::encode([0xcc; 32])) },
		{ "chainId": "release-people", "genesisHash": format!("0x{}", hex::encode([0xa1; 32])) },
	]);

	assert_eq!(chain_config(&fork, config.clone()), config);
}

/// The host decodes what the core writes as it decoded its config, so the
/// core refuses a config that is not a list of chains.
#[test]
fn a_config_that_is_not_a_list_of_chains_is_refused() {
	let refused = |config: &str| nightly().write_chain_config(config, &Kept::default()).is_err();

	assert_eq!(
		(
			refused(r#"{ "chainId": "nightly-ah" }"#),
			refused(r#"[{ "name": "no id" }]"#),
			refused(r#"[{ "chainId": 7 }]"#),
			refused("[]"),
		),
		(true, true, true, false)
	);
}

/// The nightly stack's chains, paying in pUSD.
fn nightly_paying() -> StackServices {
	StackServices { payment_asset: Some(fixtures::nightly_pusd()), ..nightly() }
}

/// The app pays in the asset its config lists, so once the core has read the
/// payment asset from its chains the config lists it as they say. Until then,
/// and when the core cannot read what it kept, the config lists the asset as
/// it did. Facts read from chains that have since restarted describe chains
/// that are gone, so they count as none.
#[test]
fn the_payment_asset_takes_the_facts_kept_for_the_running_chains() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let services = nightly_paying();
	let restarted = StackServices {
		chains: (services.chains.iter())
			.map(|chain| HostChain { cache_key: "second".to_owned(), ..chain.clone() })
			.collect(),
		..services.clone()
	};
	let config = json!([
		{ "chainId": "nightly-people", "assets": [{ "assetId": 1, "symbol": "pUSD", "precision": 6 }] },
	]);
	let people_assets = |services: &StackServices, directory: &Path| {
		let directory = directory.to_string_lossy().into_owned();
		let written = services.chain_config(&config.to_string(), directory).expect("a chain list");
		let written: Value = serde_json::from_str(&written).expect("the core writes JSON");
		written[0]["assets"].clone()
	};
	let before_any_read = people_assets(&services, directory.path());
	let facts = PaymentAssetFacts {
		pallet_index: 50,
		token: Token::try_new("pUSD".to_owned(), 6).expect("pUSD is within a token's limits"),
		sufficient_where_issued: true,
		sufficient_where_paid: true,
	};
	let chains = PaymentAssetChains::of(&services).expect("the services name a payment asset");
	futures::executor::block_on(async {
		let db = Db::open(core_db_config(directory.path())).await?;
		chains.store_facts(&db, Some(facts)).await
	})
	.expect("the facts are kept");

	let as_listed = json!([{ "assetId": 1, "symbol": "pUSD", "precision": 6 }]);
	let as_read = json!([{
		"assetId": 1,
		"symbol": "pUSD",
		"precision": 6,
		"type": "statemine",
		"typeExtras": {
			"assetId": "0x010300711704320576c8eb0b",
			"palletName": "Assets",
			"isSufficient": true,
		},
	}]);
	assert_eq!(
		[
			before_any_read,
			people_assets(&services, directory.path()),
			people_assets(&restarted, directory.path()),
			people_assets(&services, not_a_directory.path()),
		],
		[as_listed.clone(), as_read, as_listed.clone(), as_listed]
	);
}

/// A Release build whose config still describes another network's token and
/// address format shows the token the running chain's spec names, and shows
/// addresses in the format its runtime declares. Once the chain restarts from
/// genesis or its stack starts a new generation, the entry falls back to the
/// config's values until the core has read the chain again.
#[test]
fn a_stack_chain_takes_the_native_token_and_address_prefix_kept_for_the_running_chain() {
	use crate::stack::chain_property::ChainProperty;

	let directory = tempfile::tempdir().expect("a temporary directory");
	let services = nightly();
	let next_generation = StackServices {
		chains: (services.chains.iter())
			.map(|chain| HostChain { cache_key: "next generation".to_owned(), ..chain.clone() })
			.collect(),
		..services.clone()
	};
	let as_listed = json!({ "assetId": 0, "symbol": "PAS", "precision": 12 });
	let config = json!([{ "chainId": "nightly-ah", "addressPrefix": 42, "assets": [as_listed] }]);
	let token_and_prefix = |services: &StackServices| {
		let directory = directory.path().to_string_lossy().into_owned();
		let written = services.chain_config(&config.to_string(), directory).expect("a chain list");
		let written: Value = serde_json::from_str(&written).expect("the core writes JSON");
		(written[0]["assets"][0].clone(), written[0]["addressPrefix"].clone())
	};
	let before_any_read = token_and_prefix(&services);
	let asset_hub = &services.chains[1];
	let dot = NativeToken::from_properties(&json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 }));
	futures::executor::block_on(async {
		let db = Db::open(core_db_config(directory.path())).await?;
		NativeToken::store(&db, asset_hub, dot).await?;
		AddressPrefix::store(&db, asset_hub, AddressPrefix::try_new(0)).await
	})
	.expect("the token and prefix are kept");

	let as_read = (json!({ "assetId": 0, "symbol": "DOT", "precision": 10 }), json!(0));
	let as_listed = (as_listed, json!(42));
	assert_eq!(
		[before_any_read, token_and_prefix(&services), token_and_prefix(&next_generation)],
		[as_listed.clone(), as_read, as_listed]
	);
}
