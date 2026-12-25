//! [`AssetKeys`]: the keys of the layer's own coins and entries.

use core::ops::Range;
use std::sync::Arc;

use parity_scale_codec::Encode;
use zeroize::Zeroizing;

use super::{
	AssemblyError, UNLOADING_RECYCLER_CONTEXT,
	derived_keys::{DerivedKeys, PublicKeyName},
};
use crate::{
	coinage::{
		Asset, CoinSecret, PurseId,
		namespace::{
			EntrySeed, InvalidEntropy, coin_account, coin_accounts, coin_key, coins_parent,
			entry_seed,
		},
	},
	installation::InstallationId,
	runtime::{Vrf, membership::EntropyRingVrfSigner},
};

/// Derives the keys of the layer's own assets from the recovery phrase.
#[derive(Clone)]
pub struct AssetKeys {
	entropy: Zeroizing<Vec<u8>>,
	vrf: Vrf,
	derived: Arc<DerivedKeys>,
}

impl AssetKeys {
	/// The keys under `entropy`, the recovery phrase's.
	pub fn new(entropy: Zeroizing<Vec<u8>>, vrf: Vrf) -> Self {
		Self::with_derived(entropy, vrf, Arc::default())
	}

	/// The keys under `entropy`, of which `derived` remembers the public ones for the
	/// next caller. It has to be used with the same entropy only.
	pub fn with_derived(entropy: Zeroizing<Vec<u8>>, vrf: Vrf, derived: Arc<DerivedKeys>) -> Self {
		Self { entropy, vrf, derived }
	}

	/// The secret and the account of the coin `asset`.
	pub fn coin(&self, asset: &Asset) -> Result<(CoinSecret, [u8; 32]), AssemblyError> {
		match asset {
			Asset::Coin { purse, installation, index } => {
				Ok(coin_key(&self.entropy, *purse, *installation, *index)?)
			},
			Asset::PeerCoin(_) | Asset::Entry { .. } => {
				Err(AssemblyError::Missing("a coin of this layer"))
			},
		}
	}

	/// The account of the coin `asset`.
	pub fn coin_account(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		self.derived
			.key(PublicKeyName::CoinAccount(*asset), || self.derive_coin_account(asset))
	}

	fn derive_coin_account(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		let Asset::Coin { purse, installation, index } = *asset else {
			return Err(AssemblyError::Missing("a coin of this layer"));
		};
		let parent = self.derived.coin_parent(purse, installation, || {
			Ok(coins_parent(&self.entropy, purse, installation)?.public)
		})?;
		Ok(coin_account(&parent, index))
	}

	/// The accounts of the coins at `indices` of `purse` under `installation`, in order.
	pub fn coin_accounts(
		&self,
		purse: PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> Result<Vec<[u8; 32]>, InvalidEntropy> {
		coin_accounts(&self.entropy, purse, installation, indices)
	}

	/// The seed of the entry `asset`.
	pub fn entry_seed(&self, asset: &Asset) -> Result<EntrySeed, AssemblyError> {
		match asset {
			Asset::Entry { purse, installation, index } => {
				Ok(entry_seed(&self.entropy, *purse, *installation, *index))
			},
			Asset::Coin { .. } | Asset::PeerCoin(_) => Err(AssemblyError::Missing("an entry")),
		}
	}

	/// The key that a ring lists the entry `asset` by.
	pub fn member(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		self.derived.key(PublicKeyName::Member(*asset), || {
			Ok(self.vrf.member(self.entry_seed(asset)?.as_bytes())?)
		})
	}

	/// The alias that the chain marks once the entry `asset` is unloaded.
	pub fn alias(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		self.derived.key(PublicKeyName::UnloadAlias(*asset), || {
			let seed = self.entry_seed(asset)?;
			Ok(self.vrf.alias(seed.as_bytes(), &UNLOADING_RECYCLER_CONTEXT)?)
		})
	}

	/// The key of the entry `asset`, and its signature over `account`, which
	/// proves to the chain that the account loads a key it owns.
	pub fn owned_member(
		&self,
		asset: &Asset,
		account: [u8; 32],
	) -> Result<([u8; 32], [u8; 64]), AssemblyError> {
		let seed = self.entry_seed(asset)?;
		let member = self.vrf.member(seed.as_bytes())?;
		let signature = self.vrf.sign(seed.as_bytes(), &account.encode())?;
		let signature = <[u8; 64]>::try_from(signature)
			.map_err(|_| AssemblyError::Missing("a signature of 64 bytes"))?;
		Ok((member, signature))
	}

	/// A signer for each entry of `seeds`.
	pub fn entry_signers(&self, seeds: Vec<EntrySeed>) -> Vec<EntropyRingVrfSigner> {
		let signer =
			|seed: EntrySeed| EntropyRingVrfSigner::new(Zeroizing::new(*seed.as_bytes()), self.vrf);
		seeds.into_iter().map(signer).collect()
	}
}
