use std::sync::Mutex;

use futures::executor::block_on;
use serde_json::{Value, json};

use super::*;
use crate::{
	chain::Node,
	stack::{HeldAsset, PaymentAsset, fixtures},
	test_support::ScriptedProvider,
};

const BULLETIN: [u8; 32] = [0x27; 32];
const RELAY: [u8; 32] = [0x91; 32];

fn token(symbol: &str, decimals: u8) -> Token {
	Token::try_new(symbol.to_owned(), decimals).expect("the test token is within a token's limits")
}

/// The nightly stack `stack_id`, paying in pUSD, in its `generation`.
fn nightly(stack_id: &str, generation: &str) -> StackServices {
	let cache_key = &format!("{stack_id}:{generation}:0xcc");
	let chains = vec![
		fixtures::chain("AssetHub", "nightly-ah", [0xcc; 32], cache_key),
		fixtures::chain("People", "nightly-people", [0xa1; 32], cache_key),
	];
	StackServices {
		payment_asset: Some(fixtures::nightly_pusd()),
		..fixtures::services(chains, Vec::new())
	}
}

/// The file a build ships for the stack `0xkey`, as `stacks/chain-facts/`
/// holds it.
fn nightly_file() -> Value {
	json!({
		"stack": "0xkey",
		"chains": {
			"AssetHub": {
				"nativeToken": { "symbol": "PAS", "decimals": 10 },
				"addressPrefix": 0,
			},
			"People": { "addressPrefix": 42 },
		},
		"paymentAsset": {
			"pallet": "Assets",
			"id": 50000413,
			"issuerParaId": 1500,
			"palletIndex": 50,
			"token": { "symbol": "pUSD", "decimals": 6 },
			"sufficientWhereIssued": true,
			"sufficientWherePaid": false,
		},
	})
}

fn parse(file: &Value) -> Result<BundledChainFacts, serde_json::Error> {
	BundledChainFacts::parse(file.to_string().as_bytes())
}

/// A testnet restarts every few days, and a host left without these facts
/// after a restart would have no asset to pay in until the core has read the
/// new chains. A host that took them for another stack, or for another asset
/// its stack now pays in, would name and format the wrong token.
#[test]
fn facts_outlive_a_restart_and_are_given_for_no_other_stack_or_asset() {
	let bundled = parse(&nightly_file()).expect("the file parses");
	let paying_in_another_asset = StackServices {
		payment_asset: Some(PaymentAsset { id: 7, ..fixtures::nightly_pusd() }),
		..nightly("0xkey", "first")
	};

	let pusd = |asset_id: u32, key: &str, is_sufficient: bool| {
		Some(HeldAsset {
			asset_id,
			token: token("pUSD", 6),
			pallet: "Assets".to_owned(),
			key: key.to_owned(),
			is_sufficient,
		})
	};
	let facts = |asset_hub_pusd: Option<HeldAsset>, people_pusd: Option<HeldAsset>| {
		let asset_hub = ChainFacts {
			native_token: Some(token("PAS", 10)),
			address_prefix: Some(0),
			payment_asset: asset_hub_pusd,
		};
		let people =
			ChainFacts { native_token: None, address_prefix: Some(42), payment_asset: people_pusd };
		HashMap::from([("nightly-ah".to_owned(), asset_hub), ("nightly-people".to_owned(), people)])
	};
	assert_eq!(
		[nightly("0xkey", "restarted"), paying_in_another_asset, nightly("0xkey2", "first"),]
			.map(|services| bundled.facts_of(&services)),
		[
			facts(pusd(3, "50000413", true), pusd(1, "0x010300711704320576c8eb0b", false)),
			facts(None, None),
			HashMap::new(),
		]
	);
}

/// The app formats amounts and addresses with these values, so a file with
/// ones no chain could have is refused rather than shown.
#[test]
fn a_token_or_a_prefix_outside_the_limits_is_refused() {
	let mut long_decimals = nightly_file();
	long_decimals["chains"]["AssetHub"]["nativeToken"]["decimals"] = 39.into();
	let mut high_prefix = nightly_file();
	high_prefix["chains"]["People"]["addressPrefix"] = 16384.into();

	assert!(parse(&long_decimals).is_err(), "a token has at most 38 decimals");
	assert!(parse(&high_prefix).is_err(), "SS58 holds prefixes up to 16383");
}

/// The relay and the Bulletin, whose nodes run Paseo's Bulletin runtime and
/// give `relay` and DOT as their spec's properties. A node with no properties
/// to give answers with an error. The relay's node gives `relay_genesis` as
/// its genesis hash.
fn read(relay: Option<Value>, relay_genesis: [u8; 32]) -> Result<BundledChainFacts, String> {
	let node = Mutex::new(Node::new(3, 5));
	let provider = ScriptedProvider::per_chain(move |genesis_hash, request| {
		let parsed: Value = serde_json::from_str(request).expect("a JSON-RPC request");
		if parsed["method"] == "chainSpec_v1_genesisHash" {
			let genesis = if genesis_hash == RELAY { relay_genesis } else { BULLETIN };
			let answer = format!("0x{}", hex::encode(genesis));
			return vec![
				json!({ "jsonrpc": "2.0", "id": parsed["id"], "result": answer }).to_string(),
			];
		}
		if parsed["method"] != "chainSpec_v1_properties" {
			return node.lock().unwrap().respond(request);
		}
		let dot = json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
		let properties = if genesis_hash == RELAY { relay.clone() } else { Some(dot) };
		let (key, answer) = match properties {
			Some(properties) => ("result", properties),
			None => ("error", json!({ "code": -32000, "message": "no spec" })),
		};
		vec![json!({ "jsonrpc": "2.0", "id": parsed["id"], key: answer }).to_string()]
	});
	let chains = vec![
		fixtures::chain("Relay", "release-relay", RELAY, "first"),
		fixtures::chain("Bulletin", "release-bulletin", BULLETIN, "first"),
	];
	let services = fixtures::services(chains, Vec::new());
	let read = BundledChainFacts::read_over(
		"0xkey".to_owned(),
		&services,
		Arc::new(provider),
		Spawner::for_test(),
	);
	block_on(read).map_err(|error| error.to_string())
}

/// What the refresh job writes is what a build parses, and a chain whose spec
/// names no token is written without one, since such a chain can still be
/// shown with the prefix its runtime declares.
#[test]
fn a_written_file_holds_what_the_chains_say() {
	let read = read(Some(json!({})), RELAY).expect("both chains answer");

	let expected = json!({
		"stack": "0xkey",
		"chains": {
			"Bulletin": {
				"nativeToken": { "symbol": "DOT", "decimals": 10 },
				"addressPrefix": 0,
			},
			"Relay": { "addressPrefix": 0 },
		},
	});
	assert_eq!(serde_json::from_str::<Value>(&read.to_file()).expect("a JSON file"), expected);
	assert_eq!(BundledChainFacts::parse(read.to_file().as_bytes()).expect("the file parses"), read);
}

/// A file without one of the chains would leave a new install without that
/// chain's token until the core reads it, and nobody would know, so the job
/// fails and names the chain.
#[test]
fn a_chain_that_cannot_be_read_fails_the_read_by_name() {
	let error = read(None, RELAY).expect_err("the relay gives no properties");

	assert!(
		error.starts_with("the Relay chain cannot be read: "),
		"whoever reads the job's log has to see which chain failed: {error}"
	);
}

/// A node that serves another chain, as one does after a testnet restarted,
/// would have the job write that chain's token and prefix for every new
/// install.
#[test]
fn a_node_of_another_chain_fails_the_read() {
	let error = read(Some(json!({})), [0x92; 32]).expect_err("the relay's node is another chain's");

	assert!(
		error.starts_with("the Relay chain cannot be read: ") && error.contains("genesis hash"),
		"the failure names the chain and why it is refused: {error}"
	);
}
