//! What a stack's chains say of themselves, as a running core or the stack's
//! import read it from them or as the build ships it, for a host's own features.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

use super::{
	StackServices, bundled_chain_facts::BundledChainFacts, native_token::NativeToken,
	payment_asset_reads::IssuedPaymentAsset,
};
use crate::{
	host_logic::funding::DECIMALS_LIMIT,
	store::{Db, DbError},
};

/// The most Asset Hub allows for an asset's symbol.
const MAX_SYMBOL_BYTES: usize = 50;

/// A token's symbol and decimals, as a host shows them.
///
/// The symbol is 1 to 50 bytes long and there are at most 38 decimals, wherever
/// they were read from.
#[derive(Clone, PartialEq, Serialize, uniffi::Record)]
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

/// What one of a stack's chains says of itself beyond the stack's descriptor.
///
/// Each fact is what the running core read from the chain, or else what the
/// build ships or the stack's import read, and `None` when none has it. The
/// address prefix always comes from the build or the import, because a running
/// core does not read it.
#[derive(Default, PartialEq, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct ChainFacts {
	/// The token the chain's balances are in, as its spec names it.
	pub native_token: Option<Token>,
	/// The prefix of the chain's SS58 addresses, as its runtime declared it when
	/// the facts the build ships were written or the stack was imported.
	pub address_prefix: Option<u16>,
	/// The stack's payment asset, on the chain that runs Coinage. `None` on the
	/// others. The core reads it from the chain that issues it, and does not
	/// check that this chain holds it.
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

/// An asset a chain holds, as a host's own features pay in it.
#[derive(PartialEq, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct HeldAsset {
	/// The id a host keeps the asset under among the chain's assets, as
	/// [`PaymentAsset::asset_id`](super::PaymentAsset::asset_id) gives it.
	pub asset_id: u32,
	/// The asset's symbol and decimals.
	pub token: Token,
	/// The pallet that holds it, such as `Assets`.
	pub pallet: String,
	/// Its key in that pallet, the `0x`-prefixed hex of its SCALE-encoded XCM
	/// location.
	pub key: String,
}

impl StackServices {
	/// What the core knows of these chains, by [`HostChain::chain_id`]: what
	/// a running core stored in `db`, then what `bundled` says, then what the
	/// stack's import stored there.
	///
	/// [`HostChain::chain_id`]: super::HostChain::chain_id
	pub async fn known_chain_facts(
		&self,
		db: &Db,
		bundled: Option<&BundledChainFacts>,
	) -> Result<HashMap<String, ChainFacts>, DbError> {
		let mut facts = self.stored_chain_facts(db).await?;
		let imported = BundledChainFacts::stored(db, self).await?;
		for earlier in bundled.into_iter().chain(&imported) {
			for (chain_id, earlier) in earlier.facts_of(self) {
				let newer = facts.remove(&chain_id).unwrap_or_default();
				facts.insert(chain_id, newer.or(earlier));
			}
		}
		Ok(facts)
	}

	/// What a running core stored in `db` of these chains, by [`HostChain::chain_id`].
	///
	/// [`HostChain::chain_id`]: super::HostChain::chain_id
	async fn stored_chain_facts(&self, db: &Db) -> Result<HashMap<String, ChainFacts>, DbError> {
		let mut facts: HashMap<String, ChainFacts> = HashMap::new();
		for (chain_id, token) in NativeToken::stored(db, &self.chains).await? {
			facts.entry(chain_id).or_default().native_token = Some(token.into());
		}
		if let Some(issued) = IssuedPaymentAsset::of(self) &&
			let Some(payment_asset) = issued.stored_facts(db).await?
		{
			let asset = issued.asset();
			facts.entry(asset.chain_id.clone()).or_default().payment_asset =
				Some(payment_asset.held_asset(asset));
		}
		Ok(facts)
	}
}

#[cfg(test)]
mod tests;
