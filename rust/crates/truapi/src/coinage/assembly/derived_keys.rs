//! [`CachedAssetKeys`]: the keys of the layer's assets for whoever reads them at each block.

use core::hash::Hash;
use std::{collections::HashMap, sync::Arc};

use parking_lot::Mutex;
use schnorrkel::PublicKey;

use super::keys::{AssetKeys, KeysUnavailable, Seed};
use crate::{
	coinage::{Asset, PurseId},
	installation::InstallationId,
};

/// A seed, and the public keys that were derived from it so far.
///
/// Every block is read with the keys of all assets, and deriving those of a thousand
/// entries takes much of the time between two blocks. A key never changes.
pub struct CachedAssetKeys {
	seed: Arc<dyn Seed>,
	derived: Arc<DerivedKeys>,
}

impl CachedAssetKeys {
	/// The keys of `seed`, none of them derived yet.
	pub fn new(seed: Arc<dyn Seed>) -> Self {
		Self { seed, derived: Arc::default() }
	}

	/// The keys for one use. A public key that an earlier use has derived is not derived
	/// again.
	pub async fn load(&self) -> Result<AssetKeys, KeysUnavailable> {
		AssetKeys::load_with_derived(&*self.seed, self.derived.clone()).await
	}
}

/// The public keys that were derived so far. It holds no secret, so it may stay in memory
/// longer than the recovery phrase. All keys are of one seed.
#[derive(Default)]
pub struct DerivedKeys {
	/// The key above the coins of a purse under an installation.
	pub coin_parents: KeyCache<(PurseId, InstallationId), PublicKey>,
	/// The account of each coin.
	pub coin_accounts: KeyCache<Asset, [u8; 32]>,
	/// The key that a ring lists each entry by.
	pub members: KeyCache<Asset, [u8; 32]>,
	/// The alias that the chain marks once an entry is unloaded.
	pub unload_aliases: KeyCache<Asset, [u8; 32]>,
}

/// Derives each key once.
pub struct KeyCache<Name, Key>(Mutex<HashMap<Name, Key>>);

impl<Name, Key> Default for KeyCache<Name, Key> {
	fn default() -> Self {
		Self(Mutex::default())
	}
}

impl<Name: Eq + Hash, Key: Copy> KeyCache<Name, Key> {
	/// The key called `name`. It comes from `derive` the first time, and a failure is not
	/// remembered.
	pub fn get_or_derive<DeriveError>(
		&self,
		name: Name,
		derive: impl FnOnce() -> Result<Key, DeriveError>,
	) -> Result<Key, DeriveError> {
		if let Some(key) = self.0.lock().get(&name) {
			return Ok(*key);
		}
		let key = derive()?;
		self.0.lock().insert(name, key);
		Ok(key)
	}
}
