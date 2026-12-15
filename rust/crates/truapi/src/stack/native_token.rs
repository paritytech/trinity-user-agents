//! A chain's native token, as the chain's spec names it.

use parity_scale_codec::{Decode, Encode};
use serde_json::{Map, Value};

use super::chain_property::ChainProperty;

/// The `assetId` the apps' chain configs keep a chain's native token under.
const NATIVE_ASSET_ID: u64 = 0;

/// The most decimals a token can have: a balance is a `u128`, whose largest
/// value has 39 digits.
const MAX_DECIMALS: u8 = 38;

/// The longest symbol a token can have, in bytes: the most Asset Hub's
/// Assets pallet allows for an asset's symbol.
const MAX_SYMBOL_BYTES: usize = 50;

/// The token a chain's balances are in, as the chain's spec names it.
#[derive(Encode, Decode, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub struct NativeToken {
	/// Its symbol, such as `DOT`.
	pub symbol: String,
	/// The number of decimals of its amounts.
	pub decimals: u8,
}

impl NativeToken {
	/// The token that `properties`, a chain spec's properties, names in
	/// `tokenSymbol` and `tokenDecimals`.
	///
	/// A chain with several tokens lists them in arrays, its native token
	/// first, and chain specs may write the decimals as a string. `None` when
	/// either value is missing, the symbol is empty or longer than
	/// [`MAX_SYMBOL_BYTES`], or the decimals are not a number up to
	/// [`MAX_DECIMALS`].
	pub fn from_properties(properties: &Value) -> Option<Self> {
		let first = |key: &str| match properties.get(key)? {
			Value::Array(values) => values.first(),
			value => Some(value),
		};
		let symbol = first("tokenSymbol")?
			.as_str()
			.filter(|symbol| (1..=MAX_SYMBOL_BYTES).contains(&symbol.len()))?;
		let decimals: u8 = match first("tokenDecimals")? {
			Value::String(decimals) => decimals.parse().ok()?,
			decimals => u8::try_from(decimals.as_u64()?).ok()?,
		};
		(decimals <= MAX_DECIMALS).then(|| Self { symbol: symbol.to_owned(), decimals })
	}

	/// Writes the token's symbol and decimals into the native asset of
	/// `entry`, a chain's entry in the apps' `chains_v2` format: the asset
	/// with `assetId` 0. Everything else the asset carries, such as its name,
	/// icon and price id, stays. An entry that lists no such asset gets none,
	/// so a chain the app shows no native token for stays that way.
	pub fn write_into(&self, entry: &mut Map<String, Value>) {
		let assets = entry.get_mut("assets").and_then(Value::as_array_mut);
		let native = assets
			.into_iter()
			.flatten()
			.find(|asset| asset.get("assetId").and_then(Value::as_u64) == Some(NATIVE_ASSET_ID));
		if let Some(native) = native.and_then(Value::as_object_mut) {
			native.insert("symbol".to_owned(), self.symbol.clone().into());
			native.insert("precision".to_owned(), self.decimals.into());
		}
	}
}

impl ChainProperty for NativeToken {
	const NAME: &'static str = "native_token";
}

#[cfg(test)]
mod tests;
