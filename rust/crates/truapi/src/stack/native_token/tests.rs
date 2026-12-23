use futures::executor::block_on;
use serde_json::json;

use super::*;
use crate::{host_logic::funding::DECIMALS_LIMIT, stack::fixtures, store::open_memory_core_db};

fn token(symbol: &str, decimals: u8) -> NativeToken {
	NativeToken(
		Token::try_new(symbol.to_owned(), decimals)
			.expect("the test token is within a token's limits"),
	)
}

/// Chain specs write the token in several shapes: most as a string and a
/// number, Paseo's relay with the decimals as a string too, and a chain with
/// several tokens as arrays with its native one first. The app's own config
/// stays in charge when a spec has no usable token, when it gives more
/// decimals than a `u128` balance has digits for, which no real token has and
/// no host could show, or a symbol longer than Asset Hub allows for any
/// asset, which only a broken node would send.
#[test]
fn the_token_is_read_from_each_shape_a_spec_writes_it_in() {
	let shapes = [
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 10, "ss58Format": 0 }),
		json!({ "tokenSymbol": "PAS", "tokenDecimals": "10", "ss58Format": "42" }),
		json!({ "tokenSymbol": ["KAR", "KUSD"], "tokenDecimals": [12, 12] }),
		json!({ "tokenSymbol": "ETH", "tokenDecimals": 38 }),
		json!({ "tokenSymbol": "D".repeat(50), "tokenDecimals": 10 }),
		json!({ "tokenDecimals": 10 }),
		json!({ "tokenSymbol": "DOT" }),
		json!({ "tokenSymbol": "", "tokenDecimals": 10 }),
		json!({ "tokenSymbol": [], "tokenDecimals": [] }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 39 }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": 256 }),
		json!({ "tokenSymbol": "DOT", "tokenDecimals": "ten" }),
		json!({ "tokenSymbol": 7, "tokenDecimals": 10 }),
		json!({ "tokenSymbol": "D".repeat(51), "tokenDecimals": 10 }),
	];

	assert_eq!(
		shapes.iter().map(NativeToken::from_properties).collect::<Vec<_>>(),
		[
			Some(token("DOT", 10)),
			Some(token("PAS", 10)),
			Some(token("KAR", 12)),
			Some(token("ETH", 38)),
			Some(token(&"D".repeat(50), 10)),
			None,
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

/// The core database outlives a build. A row written by a build with other
/// limits, or changed on disk, must not give the app a token that the same
/// token read from a spec would not, so a stored token gets the limits a
/// spec's token gets.
#[test]
fn a_stored_token_outside_the_limits_counts_as_none() {
	let db = open_memory_core_db();
	let relay = fixtures::chain("Relay", "release-relay", [0x91; 32], "first");
	block_on(NativeToken::store(&db, &relay, Some(token("DOT", 10)))).expect("the token is kept");
	let stored = || block_on(NativeToken::stored(&db, std::slice::from_ref(&relay)));

	let within = stored().expect("the token reads");
	block_on(db.write(|tx| {
		Ok(tx.execute("UPDATE native_tokens SET decimals = ?1", [DECIMALS_LIMIT + 1])?)
	}))
	.expect("the row changes");

	assert_eq!(
		(within, stored().expect("the token reads")),
		(BTreeMap::from([("release-relay".to_owned(), token("DOT", 10))]), BTreeMap::new())
	);
}

/// A chain restarted from genesis, a new generation of its stack, or a fork
/// that shares its genesis hash may name another token, and the stack RFC has
/// a host start its chain caches fresh for each, so a token read before is
/// not taken for them. Storing answers whether the chain facts the host takes
/// change, since taking them again costs the host a chain sync. The same
/// token stored under a new cache key is a change, because until then the
/// facts held no token read from the chain.
#[test]
fn a_token_is_kept_for_the_chain_it_was_read_from() {
	let db = open_memory_core_db();
	let first = fixtures::chain("AssetHub", "release-ah", [0x68; 32], "first");
	let next_generation = fixtures::chain("AssetHub", "release-ah", [0x68; 32], "second");
	let restarted = fixtures::chain("AssetHub", "release-ah", [0x69; 32], "third");
	let stored = |chain: &HostChain| {
		block_on(NativeToken::stored(&db, std::slice::from_ref(chain))).expect("the tokens read")
	};
	let store = |chain: &HostChain, token: Option<NativeToken>| {
		block_on(NativeToken::store(&db, chain, token)).expect("the token is kept")
	};

	let changes = [
		store(&first, Some(token("DOT", 10))),
		store(&first, Some(token("DOT", 10))),
		store(&first, Some(token("DOT", 12))),
		store(&next_generation, Some(token("DOT", 12))),
	];
	let read = [stored(&first), stored(&next_generation), stored(&restarted)];
	let dropped = store(&next_generation, None);
	let kept = BTreeMap::from([("release-ah".to_owned(), token("DOT", 12))]);

	assert_eq!(
		(changes, read, dropped, stored(&next_generation)),
		(
			[true, false, true, true],
			[BTreeMap::new(), kept, BTreeMap::new()],
			true,
			BTreeMap::new()
		)
	);
}
