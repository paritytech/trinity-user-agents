//! [`DerivedKeys`]: the public keys of the layer's coins, entries and tokens, once derived.

use std::collections::HashMap;

use parking_lot::Mutex;
use schnorrkel::PublicKey;

use crate::{
	coinage::{Asset, PurseId, ledger::TokenId, namespace::InvalidEntropy},
	installation::InstallationId,
};

/// Names one public key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PublicKeyName {
	/// The account of a coin.
	CoinAccount(Asset),
	/// The key that a ring lists an entry by.
	Member(Asset),
	/// The alias that the chain marks once an entry is unloaded.
	UnloadAlias(Asset),
	/// The alias that the chain lists once a free unload token is used.
	TokenAlias(TokenId),
}

/// Remembers the public keys that were derived. It holds no secret, so it may outlive
/// the recovery phrase in memory.
///
/// A key never changes, and deriving the keys of a thousand entries takes much of the
/// time between two blocks.
#[derive(Default)]
pub struct DerivedKeys {
	coin_parents: Mutex<HashMap<(PurseId, InstallationId), PublicKey>>,
	keys: Mutex<HashMap<PublicKeyName, [u8; 32]>>,
}

impl DerivedKeys {
	/// The key above the coins of `purse` under `installation`, from `derive` the first
	/// time.
	pub fn coin_parent(
		&self,
		purse: PurseId,
		installation: InstallationId,
		derive: impl FnOnce() -> Result<PublicKey, InvalidEntropy>,
	) -> Result<PublicKey, InvalidEntropy> {
		if let Some(parent) = self.coin_parents.lock().get(&(purse, installation)) {
			return Ok(*parent);
		}
		let parent = derive()?;
		self.coin_parents.lock().insert((purse, installation), parent);
		Ok(parent)
	}

	/// The key `name`, from `derive` the first time.
	pub fn key<DeriveError>(
		&self,
		name: PublicKeyName,
		derive: impl FnOnce() -> Result<[u8; 32], DeriveError>,
	) -> Result<[u8; 32], DeriveError> {
		if let Some(key) = self.keys.lock().get(&name) {
			return Ok(*key);
		}
		let key = derive()?;
		self.keys.lock().insert(name, key);
		Ok(key)
	}
}
