//! What the core read of a stack's chains from the chains themselves, for a
//! host's own features.

use std::{collections::HashMap, path::Path};

use parity_scale_codec::{Decode, Encode, Input};

use super::{
	StackServices, address_prefix::AddressPrefix, chain_property::ChainProperty,
	native_token::NativeToken, payment_asset_reads::PaymentAssetChains,
};
use crate::{
	host_logic::funding::DECIMALS_LIMIT,
	store::{Db, DbError, core_db_config},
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
	/// when the spec names none, or none within a [`Token`]'s limits.
	pub native_token: Option<Token>,
	/// The prefix of the chain's SS58 addresses, as its runtime declares it.
	/// `None` when the runtime declares none.
	pub address_prefix: Option<u16>,
	/// The assets the stack names on the chain, such as its payment asset.
	pub assets: Vec<HeldAsset>,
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
	/// Whether an account that holds only this asset exists on the chain.
	pub is_sufficient: bool,
}

#[uniffi::export]
impl StackServices {
	/// What the core last read of the stack's chains from the chains
	/// themselves, by [`HostChain::chain_id`](super::HostChain::chain_id).
	///
	/// It comes from the core database in `database_directory`. A chain has no
	/// entry until the core has read it, and after a wipe until the core has
	/// read the new chain. The result is empty when the database does not open
	/// or read, which is logged.
	/// [`NativeStackCallbacks::chain_facts_changed`] tells the host when the
	/// result changes.
	///
	/// Blocks while it opens and reads the database.
	///
	/// [`NativeStackCallbacks::chain_facts_changed`]: crate::native::NativeStackCallbacks::chain_facts_changed
	pub fn chain_facts(&self, database_directory: String) -> HashMap<String, ChainFacts> {
		futures::executor::block_on(self.stored_chain_facts(Path::new(&database_directory)))
			.unwrap_or_else(|error| {
				tracing::warn!("what the core read of the stack's chains does not load: {error}");
				HashMap::new()
			})
	}
}

impl StackServices {
	/// The facts the core database in `directory` keeps for these chains.
	async fn stored_chain_facts(
		&self,
		directory: &Path,
	) -> Result<HashMap<String, ChainFacts>, DbError> {
		let db = Db::open(core_db_config(directory)).await?;
		let mut facts = HashMap::<String, ChainFacts>::new();
		for (chain_id, token) in NativeToken::stored(&db, &self.chains).await? {
			facts.entry(chain_id).or_default().native_token = Some(token.into());
		}
		for (chain_id, prefix) in AddressPrefix::stored(&db, &self.chains).await? {
			facts.entry(chain_id).or_default().address_prefix = Some(prefix.into());
		}
		if let Some(chains) = PaymentAssetChains::of(self) &&
			let Some(payment_asset) = chains.stored_facts(&db).await?
		{
			for (chain_id, asset) in payment_asset.held_assets(chains.asset()) {
				facts.entry(chain_id).or_default().assets.push(asset);
			}
		}
		Ok(facts)
	}
}

#[cfg(test)]
mod tests;
