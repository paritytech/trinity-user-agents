use super::*;
use crate::stack::{fixtures, payment_asset_reads::PaymentAssetFacts};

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
/// those count as none. A database that does not open leaves the host with
/// what its own config says.
#[test]
fn the_chains_are_described_once_the_running_chains_were_read() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let services = nightly("first");
	let facts = |services: &StackServices, directory: &Path| {
		services.chain_facts(directory.to_string_lossy().into_owned())
	};
	let before_any_read = facts(&services, directory.path());
	let read = PaymentAssetFacts {
		pallet_index: 50,
		token: token("pUSD", 6),
		sufficient_where_issued: true,
		sufficient_where_paid: false,
	};
	let dot = serde_json::json!({ "tokenSymbol": "DOT", "tokenDecimals": 10 });
	let chains = PaymentAssetChains::of(&services).expect("the services name a payment asset");
	futures::executor::block_on(async {
		let db = Db::open(core_db_config(directory.path())).await?;
		NativeToken::store(&db, &services.chains[0], NativeToken::from_properties(&dot)).await?;
		AddressPrefix::store(&db, &services.chains[0], AddressPrefix::try_new(0)).await?;
		chains.store_facts(&db, Some(read)).await
	})
	.expect("the facts are kept");

	let pusd = |asset_id: u32, key: &str, is_sufficient: bool| HeldAsset {
		asset_id,
		token: token("pUSD", 6),
		pallet: "Assets".to_owned(),
		key: key.to_owned(),
		is_sufficient,
	};
	let asset_hub = ChainFacts {
		native_token: Some(token("DOT", 10)),
		address_prefix: Some(0),
		assets: vec![pusd(3, "50000413", true)],
	};
	let people = ChainFacts {
		native_token: None,
		address_prefix: None,
		assets: vec![pusd(1, "0x010300711704320576c8eb0b", false)],
	};
	assert_eq!(
		[
			before_any_read,
			facts(&services, directory.path()),
			facts(&nightly("restarted"), directory.path()),
			facts(&services, not_a_directory.path()),
		],
		[
			HashMap::new(),
			HashMap::from([
				("nightly-ah".to_owned(), asset_hub),
				("nightly-people".to_owned(), people),
			]),
			HashMap::new(),
			HashMap::new(),
		]
	);
}
