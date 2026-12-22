use futures::executor::block_on;

use super::*;
use crate::{
	native::NativeRuntimeConfigError,
	stack::{chain_property::ChainProperty, fixtures, payment_asset_reads::PaymentAssetFacts},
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

/// The host pays in the copy on People, which it finds under the asset's
/// location there, shows balances in the token each chain names, and shows
/// addresses in the format its runtime declares. The core knows none of it
/// before it read the chains. A host that got facts of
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
	let read = PaymentAssetFacts {
		pallet_index: 50,
		token: token("pUSD", 6),
		sufficient_where_issued: true,
		sufficient_where_paid: false,
	};
	let dot = serde_json::json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
	let chains = PaymentAssetChains::of(&services).expect("the services name a payment asset");
	let token_kept =
		NativeToken::store(&db, &services.chains[0], NativeToken::from_properties(&dot));
	block_on(token_kept).expect("the token is kept");
	let prefix_kept = AddressPrefix::store(&db, &services.chains[0], AddressPrefix::try_new(0));
	block_on(prefix_kept).expect("the prefix is kept");
	block_on(chains.store_facts(&db, Some(read))).expect("the facts are kept");

	let pusd = |asset_id: u32, key: &str, is_sufficient: bool| {
		Some(HeldAsset {
			asset_id,
			token: token("pUSD", 6),
			pallet: "Assets".to_owned(),
			key: key.to_owned(),
			is_sufficient,
		})
	};
	let asset_hub = ChainFacts {
		native_token: Some(token("DOT", 10)),
		address_prefix: Some(0),
		payment_asset: pusd(3, "50000413", true),
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: None,
		payment_asset: pusd(1, "0x010300711704320576c8eb0b", false),
	};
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

/// The app keeps the chains it has when it cannot take the facts. Told that
/// there are none, it would save its chains without the payment asset, and
/// nothing would tell it to take the facts again.
#[test]
fn a_database_that_does_not_open_is_a_failure_and_not_an_absence_of_facts() {
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");

	let facts = nightly("first").chain_facts(not_a_directory.path().to_string_lossy().into_owned());

	assert!(matches!(facts, Err(NativeRuntimeConfigError::DatabaseUnavailable { .. })));
}
