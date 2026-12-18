//! A chain's native token, as the chain's spec names it.

use parity_scale_codec::{Decode, Encode};
use serde_json::{Map, Value};

use super::{
	AppIds,
	chain_config::{self, Token},
	chain_property::ChainProperty,
};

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

	/// Writes the token's symbol and decimals into the native asset of
	/// `entry`, a chain's entry in the apps' `chains_v2` format: the asset
	/// with `assetId` 0. Everything else the asset carries, such as its name,
	/// icon and price id, stays. An entry without that asset is left as it
	/// is, so the app still shows no native token for that chain.
	pub fn write_into(&self, entry: &mut Map<String, Value>) {
		if let Some(asset) = chain_config::asset_mut(entry, AppIds::NATIVE_ASSET_ID) {
			chain_config::write_token(asset, &self.0);
		}
	}
}

impl ChainProperty for NativeToken {
	const NAME: &'static str = "native_token";
}

#[cfg(test)]
mod tests;
