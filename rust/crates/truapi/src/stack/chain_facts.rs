//! What a stack's chains say of themselves, as the core read it from them or
//! as the build ships it, for a host's own features.

use std::collections::HashMap;

use parity_scale_codec::{Decode, Encode, Input};
use serde::{Deserialize, Deserializer, Serialize};

use super::{
	StackServices, address_prefix::AddressPrefix, bundled_chain_facts::BundledChainFacts,
	native_token::NativeToken, payment_asset_reads::PaymentAssetChains,
};
use crate::{
	host_logic::funding::DECIMALS_LIMIT,
	store::{Db, DbError},
};

/// The most Asset Hub allows for an asset's symbol.
const MAX_SYMBOL_BYTES: usize = 50;

/// A token's symbol and the number of decimals of its amounts, as a host
/// shows them.
///
/// Its symbol is 1 to 50 bytes long and it has at most 38 decimals, whether it
/// was read from a chain, decoded from the core database or parsed from the
/// facts a build ships.
#[derive(Clone, Encode, PartialEq, Serialize, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct Token {
	symbol: String,
	decimals: u8,
}

impl Token {
	/// `symbol` with `decimals`, `None` outside the limits [`Token`] names.
	pub fn try_new(symbol: String, decimals: u8) -> Option<Self> {
		let fits = (1..=MAX_SYMBOL_BYTES).contains(&symbol.len()) && decimals <= DECIMALS_LIMIT;
		fits.then_some(Self { symbol, decimals })
	}

	/// The token's symbol.
	pub fn symbol(&self) -> &str {
		&self.symbol
	}

	/// The number of decimals of the token's amounts.
	pub fn decimals(&self) -> u8 {
		self.decimals
	}
}

impl Decode for Token {
	fn decode<I: Input>(input: &mut I) -> Result<Self, parity_scale_codec::Error> {
		let symbol = String::decode(input)?;
		let decimals = u8::decode(input)?;
		Self::try_new(symbol, decimals).ok_or_else(|| "the token is outside the limits".into())
	}
}

impl<'de> Deserialize<'de> for Token {
	fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
		use serde::de::Error;

		#[derive(Deserialize)]
		struct Fields {
			symbol: String,
			decimals: u8,
		}

		let Fields { symbol, decimals } = Fields::deserialize(deserializer)?;
		Self::try_new(symbol, decimals)
			.ok_or_else(|| D::Error::custom("the token is outside the limits"))
	}
}

/// What one of a stack's chains says of itself that the stack's descriptor
/// does not.
///
/// A fact is what the core read from the chain, else the one the build ships.
/// It is `None` when there is neither: the core has not read the chain yet, or
/// the chain gave nothing the core can use.
#[derive(Default, PartialEq, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct ChainFacts {
	/// The token the chain's balances are in, as its spec names it.
	pub native_token: Option<Token>,
	/// The prefix of the chain's SS58 addresses, as its runtime declares it.
	pub address_prefix: Option<u16>,
	/// The stack's payment asset, on the chain that issues it and on the chain
	/// that runs Coinage. `None` on the others.
	pub payment_asset: Option<HeldAsset>,
}

impl ChainFacts {
	/// These facts, with those of `other` for the ones that are missing.
	pub fn or(self, other: Self) -> Self {
		Self {
			native_token: self.native_token.or(other.native_token),
			address_prefix: self.address_prefix.or(other.address_prefix),
			payment_asset: self.payment_asset.or(other.payment_asset),
		}
	}
}

/// An asset as the chain that holds it describes it.
#[derive(PartialEq, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct HeldAsset {
	/// The id a host keeps the asset under among the chain's assets, as
	/// [`KeptAsset::asset_id`](super::KeptAsset::asset_id) gives it.
	pub asset_id: u32,
	/// The asset's symbol and decimals.
	pub token: Token,
	/// The pallet that holds it, such as `Assets`.
	pub pallet: String,
	/// Its key in that pallet: a decimal number, or the `0x`-prefixed hex of a
	/// SCALE-encoded XCM location.
	pub key: String,
	/// Whether an account on the chain can exist with only this asset.
	pub is_sufficient: bool,
}

impl StackServices {
	/// What the core knows of these chains, by [`HostChain::chain_id`]: what
	/// `db` keeps, and what `bundled` says where `db` keeps nothing.
	///
	/// [`HostChain::chain_id`]: super::HostChain::chain_id
	pub async fn known_chain_facts(
		&self,
		db: &Db,
		bundled: Option<&BundledChainFacts>,
	) -> Result<HashMap<String, ChainFacts>, DbError> {
		let mut facts = self.stored_chain_facts(db).await?;
		let bundled = bundled.map(|bundled| bundled.facts_of(self)).unwrap_or_default();
		for (chain_id, bundled) in bundled {
			let stored = facts.remove(&chain_id).unwrap_or_default();
			facts.insert(chain_id, stored.or(bundled));
		}
		Ok(facts)
	}

	/// What `db` keeps of these chains, by [`HostChain::chain_id`].
	///
	/// [`HostChain::chain_id`]: super::HostChain::chain_id
	async fn stored_chain_facts(&self, db: &Db) -> Result<HashMap<String, ChainFacts>, DbError> {
		use super::chain_property::ChainProperty;

		let mut facts: HashMap<String, ChainFacts> = HashMap::new();
		for (chain_id, token) in NativeToken::stored(db, &self.chains).await? {
			facts.entry(chain_id).or_default().native_token = Some(token.into());
		}
		for (chain_id, prefix) in AddressPrefix::stored(db, &self.chains).await? {
			facts.entry(chain_id).or_default().address_prefix = Some(prefix.into());
		}
		if let Some(chains) = PaymentAssetChains::of(self) &&
			let Some(payment_asset) = chains.stored_facts(db).await?
		{
			for (chain_id, asset) in payment_asset.held_assets(chains.asset()) {
				facts.entry(chain_id).or_default().payment_asset = Some(asset);
			}
		}
		Ok(facts)
	}
}

#[cfg(test)]
mod tests;
