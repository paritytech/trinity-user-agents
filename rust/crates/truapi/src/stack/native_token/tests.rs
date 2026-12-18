use parity_scale_codec::DecodeAll;
use serde_json::json;

use super::*;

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
/// limits, or changed on disk, must not put a token into the chain config
/// that the same token read from a spec would not, so decoding a stored
/// token applies the limits a spec's token gets.
#[test]
fn a_stored_token_outside_the_limits_does_not_decode() {
	let stored = |symbol: &str, decimals: u8| {
		NativeToken::decode_all(&mut (symbol.to_owned(), decimals).encode().as_slice()).ok()
	};

	assert_eq!(
		[stored("DOT", 10), stored("DOT", 255), stored("", 10), stored(&"D".repeat(51), 10)],
		[Some(token("DOT", 10)), None, None, None]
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
