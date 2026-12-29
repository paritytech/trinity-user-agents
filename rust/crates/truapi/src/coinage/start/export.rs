//! The coins that an export hands to its payee, with their secrets.

use subxt::utils::AccountId32;

use crate::coinage::{
	Asset, CoinSecret, Exponent,
	ledger::AssetRecord,
	namespace::{InvalidEntropy, coin_key},
};

/// A coin an export hands to its payee.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ExportedCoin {
	/// The coin's account.
	pub account: AccountId32,
	/// The secret controlling it.
	pub secret: CoinSecret,
	/// Its denomination.
	pub exponent: Exponent,
}

/// `coins` with their secrets, derived from the seed.
pub fn derive_exported_coins(
	entropy: &[u8],
	coins: &[AssetRecord],
) -> Result<Vec<ExportedCoin>, InvalidEntropy> {
	coins.iter().map(|coin| derive_exported_coin(entropy, coin)).collect()
}

fn derive_exported_coin(
	entropy: &[u8],
	coin: &AssetRecord,
) -> Result<ExportedCoin, InvalidEntropy> {
	let Asset::Coin { purse, installation, index } = coin.asset else {
		unreachable!("an export hands out coins of this layer, not {:?}", coin.asset)
	};
	let (secret, account) = coin_key(entropy, purse, installation, index)?;
	Ok(ExportedCoin { account: AccountId32(account), secret, exponent: coin.exponent })
}
