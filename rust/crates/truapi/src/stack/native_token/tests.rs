use serde_json::json;

use super::*;
use crate::store::open_memory_core_db;

fn token(symbol: &str, decimals: u8) -> NativeToken {
	NativeToken { symbol: symbol.to_owned(), decimals }
}

fn chain(genesis: u8, cache_key: &str) -> HostChain {
	HostChain {
		role: "AssetHub".to_owned(),
		chain_id: "release-ah".to_owned(),
		genesis_hash: [genesis; 32],
		rpc: Vec::new(),
		cache_key: cache_key.to_owned(),
	}
}

/// Chain specs write the token in several shapes: most as a string and a
/// number, Paseo's relay with the decimals as a string too, and a chain with
/// several tokens as arrays with its native one first. A spec without a
/// usable token leaves the app's own config in charge, and so do more
/// decimals than a `u128` balance has digits for, which no real token has
/// and which a host could not show.
#[test]
fn the_token_is_read_from_each_shape_a_spec_writes_it_in() {
	let shapes = [
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 10, "ss58Format": 0 }),
		json!({ "tokenSymbol": "PAS", "tokenDecimals": "10", "ss58Format": "42" }),
		json!({ "tokenSymbol": ["KAR", "KUSD"], "tokenDecimals": [12, 12] }),
		json!({ "tokenSymbol": "ETH", "tokenDecimals": 38 }),
		json!({ "tokenDecimals": 10 }),
		json!({ "tokenSymbol": "DOT" }),
		json!({ "tokenSymbol": "", "tokenDecimals": 10 }),
		json!({ "tokenSymbol": [], "tokenDecimals": [] }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 39 }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 256 }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": "ten" }),
		json!({ "tokenSymbol": 7, "tokenDecimals": 10 }),
	];

	assert_eq!(
		shapes.iter().map(NativeToken::from_properties).collect::<Vec<_>>(),
		[
			Some(token("DOT", 10)),
			Some(token("PAS", 10)),
			Some(token("KAR", 12)),
			Some(token("ETH", 38)),
			None,
			None,
			None,
			None,
			None,
			None,
			None,
			None,
		]
	);
}

/// A Release build on Polkadot whose config still describes another
/// network's token shows the chain's own symbol and decimals, so balances
/// are not off by a power of ten. The rest of the asset is the app's.
#[test]
fn the_token_goes_into_the_native_asset_and_nothing_else() {
	let mut entry = json!({
		"chainId": "release-ah",
		"assets": [
			{ "assetId": 0, "symbol": "PAS", "precision": 12, "name": "Paseo", "icon": "pas.svg" },
			{ "assetId": 1, "symbol": "USDT", "precision": 6 },
		],
	});
	let Value::Object(object) = &mut entry else { unreachable!("the entry is an object") };

	token("DOT", 10).write_into(object);

	assert_eq!(
		entry,
		json!({
			"chainId": "release-ah",
			"assets": [
				{ "assetId": 0, "symbol": "DOT", "precision": 10, "name": "Paseo", "icon": "pas.svg" },
				{ "assetId": 1, "symbol": "USDT", "precision": 6 },
			],
		})
	);
}

/// An entry that lists no native asset is one the app shows no token for,
/// and writing the token must not add one.
#[test]
fn an_entry_without_a_native_asset_gets_none() {
	let entries = [
		json!({ "chainId": "release-bulletin", "assets": [] }),
		json!({ "chainId": "release-bulletin", "assets": [{ "assetId": 1, "symbol": "X" }] }),
		json!({ "chainId": "release-bulletin" }),
	];

	let written = entries.clone().map(|mut entry| {
		let Value::Object(object) = &mut entry else { unreachable!("each entry is an object") };
		token("DOT", 10).write_into(object);
		entry
	});

	assert_eq!(written, entries);
}

/// A chain restarted from genesis may name another token, so what was read
/// before is not taken for it. A new stack generation over the same chain
/// keeps the token, so the config does not fall back to the app's own token
/// until the next read. Storing answers whether the host's chain config
/// changes, since taking it again costs the host a chain sync.
#[test]
fn a_token_is_kept_for_the_chain_it_was_read_from() {
	let db = open_memory_core_db();
	let first = chain(0x68, "first");
	let next_generation = chain(0x68, "second");
	let restarted = chain(0x69, "third");
	let stored = |chain: &HostChain| {
		futures::executor::block_on(NativeToken::stored(&db, std::slice::from_ref(chain)))
			.expect("the tokens read")
	};
	let store = |chain: &HostChain, token: Option<NativeToken>| {
		futures::executor::block_on(NativeToken::store(&db, chain, token))
			.expect("the token is kept")
	};

	let changes = [
		store(&first, Some(token("DOT", 10))),
		store(&first, Some(token("DOT", 10))),
		store(&first, Some(token("DOT", 12))),
	];
	let read = [stored(&first), stored(&next_generation), stored(&restarted)];
	let dropped = store(&first, None);
	let kept = || BTreeMap::from([("release-ah".to_owned(), token("DOT", 12))]);

	assert_eq!(
		(changes, read, dropped, stored(&first)),
		([true, false, true], [kept(), kept(), BTreeMap::new()], true, BTreeMap::new())
	);
}
