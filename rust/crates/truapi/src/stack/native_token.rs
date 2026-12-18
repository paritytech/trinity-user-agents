//! A chain's native token, as the chain's spec names it.

use parity_scale_codec::{Decode, Encode, Input};
use serde_json::{Map, Value};

use super::{AppIds, chain_config, chain_property::ChainProperty};
use crate::host_logic::funding::DECIMALS_LIMIT;

/// The longest symbol a token can have, in bytes: the most Asset Hub's
/// Assets pallet allows for an asset's symbol.
const MAX_SYMBOL_BYTES: usize = 50;

/// The token a chain's balances are in, as the chain's spec names it.
///
/// Its symbol is 1 to [`MAX_SYMBOL_BYTES`] bytes long and it has at most
/// [`DECIMALS_LIMIT`] decimals, whether it was read from a spec or decoded
/// from the core database.
#[derive(Encode, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NativeToken {
	symbol: String,
	decimals: u8,
}

impl NativeToken {
	/// The token that `properties`, a chain spec's properties, names in
	/// `tokenSymbol` and `tokenDecimals`.
	///
	/// A chain with several tokens lists them in arrays, its native token
	/// first, and chain specs may write the decimals as a string. `None` when
	/// either value is missing, the decimals are not a number, or the token
	/// is outside the limits [`NativeToken`] names.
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
		Self::try_new(symbol.to_owned(), decimals)
	}

	/// Writes the token's symbol and decimals into the native asset of
	/// `entry`, a chain's entry in the apps' `chains_v2` format: the asset
	/// with `assetId` 0. Everything else the asset carries, such as its name,
	/// icon and price id, stays. An entry without that asset is left as it
	/// is, so the app still shows no native token for that chain.
	pub fn write_into(&self, entry: &mut Map<String, Value>) {
		if let Some(asset) = chain_config::asset_mut(entry, AppIds::NATIVE_ASSET_ID) {
			chain_config::write_token(asset, &self.symbol, self.decimals);
		}
	}

	/// `symbol` with `decimals`, `None` outside the limits [`NativeToken`]
	/// names.
	fn try_new(symbol: String, decimals: u8) -> Option<Self> {
		let fits = (1..=MAX_SYMBOL_BYTES).contains(&symbol.len()) && decimals <= DECIMALS_LIMIT;
		fits.then_some(Self { symbol, decimals })
	}
}

impl Decode for NativeToken {
	fn decode<I: Input>(input: &mut I) -> Result<Self, parity_scale_codec::Error> {
		let symbol = String::decode(input)?;
		let decimals = u8::decode(input)?;
		Self::try_new(symbol, decimals).ok_or_else(|| "the token is outside the limits".into())
	}
}

impl ChainProperty for NativeToken {
	const NAME: &'static str = "native_token";
}

#[cfg(test)]
mod tests;
