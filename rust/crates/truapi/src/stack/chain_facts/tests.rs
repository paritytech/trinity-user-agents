use futures::executor::block_on;

use super::*;
use crate::{
	native::NativeRuntimeConfigError,
	stack::{PaymentAsset, fixtures, payment_asset_reads::PaymentAssetFacts},
	store::open_memory_core_db,
};

/// pUSD as the core reads it.
fn read_pusd() -> PaymentAssetFacts {
	PaymentAssetFacts { pallet_index: 50, token: fixtures::token("pUSD", 6) }
}

/// Keeps `symbol` in `db` as the token the core read from the Asset Hub of
/// `services`.
fn keep_token(db: &Db, services: &StackServices, symbol: &str) {
	let properties = serde_json::json!({ "tokenSymbol": symbol, "tokenDecimals": 10 });
	let token = NativeToken::from_properties(&properties);
	block_on(NativeToken::store(db, &services.chains[0], token)).expect("the token is kept");
}

/// The facts file of a build on Paseo Next, older than what the chains say.
fn bundled_file() -> Vec<u8> {
	let facts = serde_json::json!({
		"stack": "0xkey",
		"chains": {
			"AssetHub": {
				"nativeToken": { "symbol": "OLD", "decimals": 12 },
				"addressPrefix": 0,
			},
			"People": { "addressPrefix": 42 },
		},
		"paymentAsset": {
			"pallet": "Assets",
			"id": 50000413,
			"issuerParaId": 1500,
			"palletIndex": 50,
			"token": { "symbol": "OLD", "decimals": 12 },
		},
	});
	facts.to_string().into_bytes()
}

/// The host pays in the copy on People, which it finds under the asset's
/// location there, and shows balances in the token each chain names. The core
/// knows none of it before it read the chains. A host that got facts of
/// chains that have since restarted would pay in an asset that is gone, so
/// those count as none.
#[test]
fn the_chains_are_described_once_the_running_chains_were_read() {
	let db = open_memory_core_db();
	let services = fixtures::nightly("first");
	let facts = |services: &StackServices| {
		block_on(services.stored_chain_facts(&db)).expect("the database reads")
	};
	let before_any_read = facts(&services);
	let issued = IssuedPaymentAsset::of(&services).expect("the services name a payment asset");
	keep_token(&db, &services, "DOT");
	block_on(issued.store_facts(&db, Some(read_pusd()))).expect("the facts are kept");

	let asset_hub = ChainFacts {
		native_token: Some(fixtures::token("DOT", 10)),
		address_prefix: None,
		payment_asset: None,
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: None,
		payment_asset: Some(fixtures::held_pusd()),
	};
	assert_eq!(
		[before_any_read, facts(&services), facts(&fixtures::nightly("restarted"))],
		[
			HashMap::new(),
			HashMap::from([
				("nightly-ah".to_owned(), asset_hub),
				("nightly-people".to_owned(), people),
			]),
			HashMap::new(),
		]
	);
}

/// A new install shows balances and addresses from the facts its build ships.
/// What the core has read from a chain since then is newer, so it wins.
#[test]
fn bundled_facts_stand_in_only_for_what_was_not_read() {
	let db = open_memory_core_db();
	let services = fixtures::nightly("0xkey:first");
	let bundled = StackChainFacts::parse(&bundled_file()).expect("a facts file");
	keep_token(&db, &services, "PAS");
	let issued = IssuedPaymentAsset::of(&services).expect("the services name a payment asset");
	block_on(issued.store_facts(&db, Some(read_pusd()))).expect("the facts are kept");

	let facts = block_on(services.known_chain_facts(&db, Some(&bundled)));

	let asset_hub = ChainFacts {
		native_token: Some(fixtures::token("PAS", 10)),
		address_prefix: Some(0),
		payment_asset: None,
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: Some(42),
		payment_asset: Some(fixtures::held_pusd()),
	};
	assert_eq!(
		facts.expect("the database reads"),
		HashMap::from([
			("nightly-ah".to_owned(), asset_hub),
			("nightly-people".to_owned(), people),
		])
	);
}

/// A running core read a chain last, so what it read is newest. The file a build
/// ships comes next, and what an import read fills in the rest.
#[test]
fn a_fact_comes_from_the_core_then_the_build_then_the_import() {
	let db = open_memory_core_db();
	let services = fixtures::nightly("0xkey:first");
	let file = |chains: serde_json::Value| {
		let file = serde_json::json!({ "stack": "0xkey", "chains": chains });
		StackChainFacts::parse(file.to_string().as_bytes()).expect("a facts file")
	};
	let token = |symbol: &str| serde_json::json!({ "symbol": symbol, "decimals": 10 });
	let bundled = file(serde_json::json!({
		"AssetHub": { "nativeToken": token("BUILD"), "addressPrefix": 1 },
		"People": { "nativeToken": token("BUILD") },
	}));
	let imported = file(serde_json::json!({
		"AssetHub": { "nativeToken": token("IMPORT"), "addressPrefix": 2 },
		"People": { "nativeToken": token("IMPORT"), "addressPrefix": 2 },
	}));
	block_on(imported.store(&db)).expect("the facts are kept");
	keep_token(&db, &services, "CORE");

	let facts = block_on(services.known_chain_facts(&db, Some(&bundled)));

	let chain = |symbol: &str, address_prefix: u16| ChainFacts {
		native_token: Some(fixtures::token(symbol, 10)),
		address_prefix: Some(address_prefix),
		payment_asset: None,
	};
	assert_eq!(
		facts.expect("the database reads"),
		HashMap::from([
			("nightly-ah".to_owned(), chain("CORE", 1)),
			("nightly-people".to_owned(), chain("BUILD", 2)),
		])
	);
}

/// A launch without the database still needs the payment asset, so it gets the
/// facts its build ships. When there are none, or they are of another stack or
/// payment asset, the call fails: an app given chains without the asset would
/// save them, and nothing would tell it to take the facts again.
#[test]
fn without_a_database_the_facts_are_the_bundled_ones_or_a_failure() {
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let unopened = || Some(not_a_directory.path().to_string_lossy().into_owned());
	let services = fixtures::nightly("0xkey:first");
	let mut paying_in_another = fixtures::nightly("0xkey:first");
	paying_in_another.payment_asset = Some(PaymentAsset { id: 1984, ..fixtures::nightly_pusd() });
	let bundled = || Some(bundled_file());

	let shipped = || {
		let old = || fixtures::token("OLD", 12);
		let asset_hub =
			ChainFacts { native_token: Some(old()), address_prefix: Some(0), payment_asset: None };
		let people = ChainFacts {
			native_token: None,
			address_prefix: Some(42),
			payment_asset: Some(HeldAsset { token: old(), ..fixtures::held_pusd() }),
		};
		Some(HashMap::from([
			("nightly-ah".to_owned(), asset_hub),
			("nightly-people".to_owned(), people),
		]))
	};
	assert_eq!(
		[unopened(), None].map(|directory| services.chain_facts(directory, bundled()).ok()),
		[shipped(), shipped()]
	);
	for failure in [
		services.chain_facts(unopened(), None),
		services.chain_facts(None, None),
		fixtures::nightly("0xother:first").chain_facts(unopened(), bundled()),
		paying_in_another.chain_facts(unopened(), bundled()),
	] {
		assert!(
			matches!(failure, Err(NativeRuntimeConfigError::DatabaseUnavailable { .. })),
			"the host has to learn that the database is what it lacks: {failure:?}"
		);
	}
}

/// An imported stack has no file from the build, and its testnet restarts like
/// any other. The facts its import stored then stand in as a shipped file would:
/// they outlive the restart, what the core has read since comes first, and no
/// other stack gets them.
#[test]
fn an_imports_facts_stand_in_as_a_shipped_file_does() {
	let db = open_memory_core_db();
	for stack in ["0xanother", "0xkey"] {
		let mut file: serde_json::Value =
			serde_json::from_slice(&bundled_file()).expect("a JSON file");
		file["stack"] = stack.into();
		let imported: StackChainFacts = serde_json::from_value(file).expect("a facts file");
		block_on(imported.store(&db)).expect("the facts are kept");
	}
	let running = fixtures::nightly("0xkey:restarted");
	keep_token(&db, &running, "PAS");
	let facts = |services: StackServices| {
		block_on(services.known_chain_facts(&db, None)).expect("the database reads")
	};

	let asset_hub = ChainFacts {
		native_token: Some(fixtures::token("PAS", 10)),
		address_prefix: Some(0),
		payment_asset: None,
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: Some(42),
		payment_asset: Some(HeldAsset {
			token: fixtures::token("OLD", 12),
			..fixtures::held_pusd()
		}),
	};
	assert_eq!(
		[facts(running), facts(fixtures::nightly("0xother:first"))],
		[
			HashMap::from([
				("nightly-ah".to_owned(), asset_hub),
				("nightly-people".to_owned(), people),
			]),
			HashMap::new(),
		]
	);
}
