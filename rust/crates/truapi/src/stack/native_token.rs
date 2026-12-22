//! A chain's native token, as the chain's spec names it.

use parity_scale_codec::{Decode, Encode};
use serde_json::Value;

use super::{chain_facts::Token, chain_property::ChainProperty};

/// The token a chain's balances are in, as the chain's spec names it.
#[derive(Encode, Decode, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NativeToken(Token);

impl NativeToken {
	/// The token that `properties`, a chain spec's properties, names in
	/// `tokenSymbol` and `tokenDecimals`.
	///
	/// A chain with several tokens lists them in arrays, its native token
	/// first, and chain specs may write the decimals as a string. `None` when
	/// either value is missing, the decimals are not a number, or the token
	/// is outside the limits [`Token`] names.
	pub fn from_properties(properties: &Value) -> Option<Self> {
		let first = |key: &str| match properties.get(key)? {
			Value::Array(values) => values.first(),
			value => Some(value),
		};
		let symbol = first("tokenSymbol")?.as_str()?;
		let decimals: u8 = match first("tokenDecimals")? {
			Value::String(decimals) => decimals.parse().ok()?,
			decimals => u8::try_from(decimals.as_u64()?).ok()?,
		};
		Token::try_new(symbol.to_owned(), decimals).map(Self)
	}
}

impl From<NativeToken> for Token {
	fn from(NativeToken(token): NativeToken) -> Self {
		token
	}
}

impl ChainProperty for NativeToken {
	const NAME: &'static str = "native_token";
}

#[cfg(test)]
mod tests;
