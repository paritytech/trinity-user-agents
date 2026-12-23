//! What the core read of a stack's chains from the chains themselves, for a
//! host's own features.

use std::collections::HashMap;

use parity_scale_codec::{Decode, Encode, Input};

use super::{StackServices, native_token::NativeToken, payment_asset_reads::IssuedPaymentAsset};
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
/// was read from a chain or decoded from the core database.
#[derive(Clone, Encode, PartialEq, uniffi::Record)]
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

/// What one of a stack's chains says of itself that the stack's descriptor
/// does not.
#[derive(Default, PartialEq, uniffi::Record)]
#[cfg_attr(test, derive(Debug))]
pub struct ChainFacts {
	/// The token the chain's balances are in, as its spec names it. `None`
	/// until the core has read it, and when the spec names none within a
	/// [`Token`]'s limits.
	pub native_token: Option<Token>,
	/// The stack's payment asset, on the chain that runs Coinage. `None` on the
	/// others, and until the core has read it.
	pub payment_asset: Option<HeldAsset>,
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
	/// What `db` keeps of these chains, by [`HostChain::chain_id`].
	///
	/// [`HostChain::chain_id`]: super::HostChain::chain_id
	pub async fn stored_chain_facts(
		&self,
		db: &Db,
	) -> Result<HashMap<String, ChainFacts>, DbError> {
		use super::chain_property::ChainProperty;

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
