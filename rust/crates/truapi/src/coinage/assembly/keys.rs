//! [`AssetKeys`]: the keys of the layer's own coins and entries.

use core::ops::Range;
use std::sync::{Arc, Weak};

use subxt::utils::AccountId32;
use zeroize::Zeroizing;

use super::{AssemblyError, UNLOADING_RECYCLER_CONTEXT, cached_asset_keys::DerivedKeys};
use crate::{
	coinage::{
		Asset, CoinSecret, PurseId,
		namespace::{
			EntrySeed, coin_account, coin_accounts, coin_key, coins_parent, entry_key, entry_seed,
		},
	},
	host_internal::sso_messages::RingVrfError,
	installation::InstallationId,
	runtime::{Vrf, load_vrf, membership::EntropyRingVrfSigner},
};

/// The recovery phrase's entropy, which derives every key the layer uses.
pub trait Seed: Send + Sync {
	/// The entropy, or none while it is unavailable. It is wiped from memory when
	/// it is dropped.
	fn entropy(&self) -> Option<Zeroizing<Vec<u8>>>;
}

impl<Source: Seed> Seed for Weak<Source> {
	fn entropy(&self) -> Option<Zeroizing<Vec<u8>>> {
		self.upgrade()?.entropy()
	}
}

/// Why no keys can be derived now.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error)]
pub enum KeysUnavailable {
	/// The seed is unavailable, for example before a user signs in.
	#[display("the seed is unavailable")]
	Seed,
	/// The ring-VRF module did not load.
	#[display("the ring-VRF module did not load: {_0}")]
	Vrf(#[error(not(source))] RingVrfError),
}

/// Derives the keys of the layer's own assets from the recovery phrase.
#[derive(Clone)]
pub struct AssetKeys {
	entropy: Zeroizing<Vec<u8>>,
	vrf: Vrf,
	derived: Arc<DerivedKeys>,
}

impl AssetKeys {
	/// The keys under the entropy of `seed`.
	pub async fn load(seed: &dyn Seed) -> Result<Self, KeysUnavailable> {
		Self::load_with_derived(seed, Arc::default()).await
	}

	/// The same, but public keys that are in `derived` are not derived again, and new ones are
	/// added to it. So `derived` belongs to one seed, see
	/// [`CachedAssetKeys`](super::CachedAssetKeys).
	pub async fn load_with_derived(
		seed: &dyn Seed,
		derived: Arc<DerivedKeys>,
	) -> Result<Self, KeysUnavailable> {
		let entropy = seed.entropy().ok_or(KeysUnavailable::Seed)?;
		let vrf = load_vrf().await.map_err(KeysUnavailable::Vrf)?;
		Ok(Self { entropy, vrf, derived })
	}

	/// The secret and the account of the coin `asset`.
	pub fn coin(&self, asset: &Asset) -> Result<(CoinSecret, [u8; 32]), AssemblyError> {
		match asset {
			Asset::Coin { purse, installation, index } => {
				Ok(coin_key(&self.entropy, *purse, *installation, *index)?)
			},
			Asset::PeerCoin(_) | Asset::Entry { .. } => Err(AssemblyError::NotAnOwnCoin),
		}
	}

	/// The account of the coin `asset`.
	pub fn coin_account(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		let Asset::Coin { purse, installation, index } = *asset else {
			return Err(AssemblyError::NotAnOwnCoin);
		};
		let parent = self.derived.coin_parents.get_or_derive((purse, installation), || {
			coins_parent(&self.entropy, purse, installation).map(|parent| parent.public)
		})?;
		self.derived
			.coin_accounts
			.get_or_derive(*asset, || Ok(coin_account(&parent, index)))
	}

	/// Derives the accounts of the coins at `indices` of `purse` under `installation`, in order.
	/// They are not kept, because a scan reads each of them once.
	pub fn derive_coin_accounts(
		&self,
		purse: PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> Result<Vec<AccountId32>, AssemblyError> {
		Ok(coin_accounts(&self.entropy, purse, installation, indices)?)
	}

	/// The seed of the entry `asset`.
	pub fn entry_seed(&self, asset: &Asset) -> Result<EntrySeed, AssemblyError> {
		match asset {
			Asset::Entry { purse, installation, index } => {
				Ok(entry_seed(&self.entropy, *purse, *installation, *index))
			},
			Asset::Coin { .. } | Asset::PeerCoin(_) => Err(AssemblyError::NotAnEntry),
		}
	}

	/// The key that a ring lists the entry `asset` by.
	pub fn member(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		self.derived
			.members
			.get_or_derive(*asset, || Ok(self.vrf.member(self.entry_seed(asset)?.as_bytes())?))
	}

	/// Derives the keys that rings list the entries at `indices` of `purse` under `installation`
	/// by, in order. They are not kept, because a scan reads each of them once.
	pub fn derive_members(
		&self,
		purse: PurseId,
		installation: InstallationId,
		indices: Range<u32>,
	) -> Result<Vec<[u8; 32]>, AssemblyError> {
		let member = |index| {
			let (_, member) = entry_key(&self.entropy, purse, installation, index, &self.vrf)?;
			Ok(member)
		};
		indices.map(member).collect()
	}

	/// The alias that the chain marks once the entry `asset` is unloaded.
	pub fn alias(&self, asset: &Asset) -> Result<[u8; 32], AssemblyError> {
		self.derived.unload_aliases.get_or_derive(*asset, || {
			let seed = self.entry_seed(asset)?;
			Ok(self.vrf.alias(seed.as_bytes(), &UNLOADING_RECYCLER_CONTEXT)?)
		})
	}

	/// The key of the entry `asset`, and its signature over `account`, which
	/// proves to the chain that the account loads a key it owns.
	pub fn member_with_ownership_proof(
		&self,
		asset: &Asset,
		account: &AccountId32,
	) -> Result<([u8; 32], [u8; 64]), AssemblyError> {
		let seed = self.entry_seed(asset)?;
		let member = self.vrf.member(seed.as_bytes())?;
		let signature = self.vrf.sign(seed.as_bytes(), &account.0)?;
		let length = signature.len();
		let signature = <[u8; 64]>::try_from(signature)
			.map_err(|_| AssemblyError::SignatureLength { length })?;
		Ok((member, signature))
	}

	/// A signer for each entry of `seeds`.
	pub fn entry_signers(&self, seeds: Vec<EntrySeed>) -> Vec<EntropyRingVrfSigner> {
		let signer =
			|seed: EntrySeed| EntropyRingVrfSigner::new(Zeroizing::new(*seed.as_bytes()), self.vrf);
		seeds.into_iter().map(signer).collect()
	}
}
