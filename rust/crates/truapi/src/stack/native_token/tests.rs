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
/// limits, or changed on disk, must not give the app a token that the same
/// token read from a spec would not, so decoding a stored token applies the
/// limits a spec's token gets.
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
