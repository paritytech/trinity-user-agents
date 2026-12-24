//! [`WalletRingVrfSigner`]: proves with a ring-VRF key of the active wallet,
//! and [`WalletPersonhoodKeys`] hands one out for each personhood collection.

use crate::runtime::personhood::{PersonhoodCollection, PersonhoodKeys};
use zeroize::Zeroizing;

use super::{ProductAllocation, WalletAccountHolder, WalletKeys};
use crate::{
	host_internal::sso_messages::RingVrfError,
	runtime::{
		authority::{AccountHolder, AuthorityError, AuthoritySession},
		membership::{
			EntropyRingVrfSigner, RingExponent, RingVrfMultiContextProof, RingVrfProof,
			RingVrfPublicKey, RingVrfSigner, RingVrfSignerError,
		},
		vrf::Vrf,
	},
};
use truapi::latest::ProductAccountId;

/// Which of the wallet's ring-VRF keys a [`WalletRingVrfSigner`] proves with.
pub enum WalletRingVrfKey {
	/// The reserved `peopl.<suffix>` key of a personhood collection.
	Personhood(PersonhoodCollection),
	/// The original Lite key of a wallet migrated from the dot stack.
	MigratedLite,
	/// A product's RFC-0024 key.
	Product(ProductAccountId),
}

impl WalletRingVrfKey {
	pub(super) fn entropy(&self, keys: &WalletKeys) -> Result<Zeroizing<[u8; 32]>, RingVrfError> {
		match self {
			Self::Personhood(collection) => Ok(keys.personhood_entropy(*collection)),
			Self::MigratedLite => {
				Ok(Zeroizing::new(keys.entropy.derive_lite_person_ring_vrf_entropy("dot")))
			},
			Self::Product(handle) => keys.ring_vrf_entropy(handle),
		}
	}
}

/// The personhood keys of the wallet a call began under.
///
/// It offers a key for both collections. The chain decides which of them
/// holds the person, not local state. So the signing host and the paired host
/// never disagree about it.
pub struct WalletPersonhoodKeys<'a> {
	wallet: &'a WalletAccountHolder,
	session: &'a AuthoritySession,
	vrf: Vrf,
	migrated_lite: bool,
	allocation: Option<ProductAllocation<'a>>,
}

impl<'a> WalletPersonhoodKeys<'a> {
	/// The personhood keys of the wallet `session` holds, proving through
	/// `vrf`.
	pub fn new(wallet: &'a WalletAccountHolder, session: &'a AuthoritySession, vrf: Vrf) -> Self {
		Self { wallet, session, vrf, migrated_lite: false, allocation: None }
	}

	pub(super) fn migrated_lite(
		wallet: &'a WalletAccountHolder,
		session: &'a AuthoritySession,
		vrf: Vrf,
	) -> Self {
		Self { wallet, session, vrf, migrated_lite: true, allocation: None }
	}
	pub(super) fn for_allocation(mut self, allocation: Option<ProductAllocation<'a>>) -> Self {
		self.allocation = allocation;
		self
	}
}

impl PersonhoodKeys for WalletPersonhoodKeys<'_> {
	fn signer(&self, collection: PersonhoodCollection) -> Option<Box<dyn RingVrfSigner + '_>> {
		let key = if self.migrated_lite {
			if collection != PersonhoodCollection::LitePeople {
				return None;
			}
			WalletRingVrfKey::MigratedLite
		} else {
			WalletRingVrfKey::Personhood(collection)
		};
		let mut signer = WalletRingVrfSigner::new(self.wallet, self.session, self.vrf, key);
		signer.allocation = self.allocation;
		Some(Box::new(signer))
	}
}

/// Proves with one ring-VRF key of the wallet a call began under.
///
/// Each use takes the secret under the wallet lock and proves outside it, so
/// a proof does not stall signing calls, locks and wallet switches. A proof
/// made while the session ended fails with [`RingVrfSignerError::SessionEnded`].
pub struct WalletRingVrfSigner<'a> {
	wallet: &'a WalletAccountHolder,
	session: &'a AuthoritySession,
	vrf: Vrf,
	key: WalletRingVrfKey,
	allocation: Option<ProductAllocation<'a>>,
}

impl<'a> WalletRingVrfSigner<'a> {
	/// A signer for `key` of the wallet `session` holds, proving through `vrf`.
	pub fn new(
		wallet: &'a WalletAccountHolder,
		session: &'a AuthoritySession,
		vrf: Vrf,
		key: WalletRingVrfKey,
	) -> Self {
		Self { wallet, session, vrf, key, allocation: None }
	}

	/// The key's secret, as a signer that holds it for one use.
	fn entropy_signer(&self) -> Result<EntropyRingVrfSigner, RingVrfSignerError> {
		if self.allocation.is_some() {
			self.require_session()?;
		}
		let entropy = self
			.wallet
			.with_keys(self.session, |keys| Ok::<_, AuthorityError>(self.key.entropy(keys)))
			.map_err(|_| RingVrfSignerError::SessionEnded)?;
		Ok(EntropyRingVrfSigner::new(entropy?, self.vrf))
	}

	/// Fails with [`RingVrfSignerError::SessionEnded`] when the session the
	/// signer was built for is no longer the wallet's.
	fn require_session(&self) -> Result<(), RingVrfSignerError> {
		match self.allocation {
			Some(allocation) => allocation.require_current(self.wallet),
			None => self.wallet.require_current_session(self.session).map(drop),
		}
		.map_err(|_| RingVrfSignerError::SessionEnded)
	}
}

impl RingVrfSigner for WalletRingVrfSigner<'_> {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		self.entropy_signer()?.member_key()
	}

	fn alias(&self, context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		self.entropy_signer()?.alias(context)
	}

	fn create_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		let proof = self.entropy_signer()?.create_proof(ring, exponent, context, message)?;
		self.require_session()?;
		Ok(proof)
	}

	fn create_multi_context_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		let signer = self.entropy_signer()?;
		let proof = signer.create_multi_context_proof(ring, exponent, contexts, message)?;
		self.require_session()?;
		Ok(proof)
	}
}
