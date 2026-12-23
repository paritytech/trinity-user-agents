use futures::executor::block_on;

use super::*;
use crate::{
	stack::{PaymentAsset, fixtures, payment_asset_reads::PaymentAssetFacts},
	store::open_memory_core_db,
};

fn token(symbol: &str, decimals: u8) -> Token {
	Token::try_new(symbol.to_owned(), decimals).expect("the test token is within a token's limits")
}

/// The nightly stack, paying in pUSD, whose chains run as `cache_key` names
/// them.
fn nightly(cache_key: &str) -> StackServices {
	let chains = vec![
		fixtures::chain("AssetHub", "nightly-ah", [0xcc; 32], cache_key),
		fixtures::chain("People", "nightly-people", [0xa1; 32], cache_key),
	];
	StackServices {
		payment_asset: Some(fixtures::nightly_pusd()),
		..fixtures::services(chains, Vec::new())
	}
}

/// pUSD as the core reads it.
fn read_pusd() -> PaymentAssetFacts {
	PaymentAssetFacts { pallet_index: 50, token: token("pUSD", 6) }
}

/// pUSD as the host pays in it on People.
fn held_pusd() -> HeldAsset {
	HeldAsset {
		asset_id: 1,
		token: token("pUSD", 6),
		pallet: "Assets".to_owned(),
		key: "0x010300711704320576c8eb0b".to_owned(),
	}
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
	let services = nightly("first");
	let facts = |services: &StackServices| {
		block_on(services.stored_chain_facts(&db)).expect("the database reads")
	};
	let before_any_read = facts(&services);
	let dot = serde_json::json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
	let issued = IssuedPaymentAsset::of(&services).expect("the services name a payment asset");
	let token_kept =
		NativeToken::store(&db, &services.chains[0], NativeToken::from_properties(&dot));
	block_on(token_kept).expect("the token is kept");
	block_on(issued.store_facts(&db, Some(read_pusd()))).expect("the facts are kept");

	let asset_hub = ChainFacts {
		native_token: Some(token("DOT", 10)),
		address_prefix: None,
		payment_asset: None,
	};
	let people =
		ChainFacts { native_token: None, address_prefix: None, payment_asset: Some(held_pusd()) };
	assert_eq!(
		[before_any_read, facts(&services), facts(&nightly("restarted"))],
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
	let services = nightly("0xkey:first");
	let bundled = BundledChainFacts::parse(&bundled_file()).expect("a facts file");
	let pas = serde_json::json!({ "tokenSymbol": "PAS", "tokenDecimals": 10 });
	let token_kept =
		NativeToken::store(&db, &services.chains[0], NativeToken::from_properties(&pas));
	block_on(token_kept).expect("the token is kept");
	let issued = IssuedPaymentAsset::of(&services).expect("the services name a payment asset");
	block_on(issued.store_facts(&db, Some(read_pusd()))).expect("the facts are kept");

	let facts = block_on(services.known_chain_facts(&db, Some(&bundled)));

	let asset_hub = ChainFacts {
		native_token: Some(token("PAS", 10)),
		address_prefix: Some(0),
		payment_asset: None,
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: Some(42),
		payment_asset: Some(held_pusd()),
	};
	assert_eq!(
		facts.expect("the database reads"),
		HashMap::from([
			("nightly-ah".to_owned(), asset_hub),
			("nightly-people".to_owned(), people),
		])
	);
}

/// A launch without the database still needs the payment asset, and a new
/// install has no chains saved to fall back on, so it gets what its build
/// ships. When the build ships no file, or one of another stack or payment
/// asset, the call fails: given chains without the asset, the app would save
/// them, and nothing would tell it to take the facts again.
#[test]
fn without_a_database_the_facts_are_the_bundled_ones_or_a_failure() {
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let unopened = || Some(not_a_directory.path().to_string_lossy().into_owned());
	let services = nightly("0xkey:first");
	let mut paying_in_another = nightly("0xkey:first");
	paying_in_another.payment_asset = Some(PaymentAsset { id: 1984, ..fixtures::nightly_pusd() });
	let bundled = || Some(bundled_file());

	let shipped = || {
		let old = || token("OLD", 12);
		let asset_hub =
			ChainFacts { native_token: Some(old()), address_prefix: Some(0), payment_asset: None };
		let people = ChainFacts {
			native_token: None,
			address_prefix: Some(42),
			payment_asset: Some(HeldAsset { token: old(), ..held_pusd() }),
		};
		Some(HashMap::from([
			("nightly-ah".to_owned(), asset_hub),
			("nightly-people".to_owned(), people),
		]))
	};
	assert_eq!(
		[
			services.chain_facts(unopened(), bundled()).ok(),
			services.chain_facts(None, bundled()).ok(),
			services.chain_facts(unopened(), None).ok(),
			nightly("0xother:first").chain_facts(unopened(), bundled()).ok(),
			paying_in_another.chain_facts(unopened(), bundled()).ok(),
		],
		[shipped(), shipped(), None, None, None]
	);
}
