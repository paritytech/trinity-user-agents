//! [`WalletRingVrfSigner`]: proves with a ring-VRF key of the active wallet,
//! and [`WalletPersonhoodKeys`] hands one out for each personhood collection.

use zeroize::Zeroizing;

use super::{WalletAccountHolder, WalletKeys};
use crate::{
	host_internal::sso_messages::RingVrfError,
	runtime::{
		authority::{AccountHolder, AuthorityError, AuthoritySession},
		membership::{
			EntropyRingVrfSigner, RingExponent, RingVrfMultiContextProof, RingVrfProof,
			RingVrfPublicKey, RingVrfSigner, RingVrfSignerError,
		},
		statement_allowance::{PersonhoodKeys, collection::PersonhoodCollection},
		vrf::Vrf,
	},
};
use truapi::latest::ProductAccountId;

/// Which of the wallet's ring-VRF keys a [`WalletRingVrfSigner`] proves with.
pub enum WalletRingVrfKey {
	/// The reserved `peopl.<suffix>` key of a personhood collection.
	Personhood(PersonhoodCollection),
	/// A product's RFC-0024 key.
	Product(ProductAccountId),
}

impl WalletRingVrfKey {
	fn entropy(&self, keys: &WalletKeys) -> Result<Zeroizing<[u8; 32]>, RingVrfError> {
		match self {
			Self::Personhood(collection) => Ok(keys.personhood_entropy(*collection)),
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
}

impl<'a> WalletPersonhoodKeys<'a> {
	/// The personhood keys of the wallet `session` holds, proving through
	/// `vrf`.
	pub fn new(wallet: &'a WalletAccountHolder, session: &'a AuthoritySession, vrf: Vrf) -> Self {
		Self { wallet, session, vrf }
	}
}

impl PersonhoodKeys for WalletPersonhoodKeys<'_> {
	fn signer(&self, collection: PersonhoodCollection) -> Option<Box<dyn RingVrfSigner + '_>> {
		let key = WalletRingVrfKey::Personhood(collection);
		Some(Box::new(WalletRingVrfSigner::new(self.wallet, self.session, self.vrf, key)))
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
}

impl<'a> WalletRingVrfSigner<'a> {
	/// A signer for `key` of the wallet `session` holds, proving through `vrf`.
	pub fn new(
		wallet: &'a WalletAccountHolder,
		session: &'a AuthoritySession,
		vrf: Vrf,
		key: WalletRingVrfKey,
	) -> Self {
		Self { wallet, session, vrf, key }
	}

	/// The key's secret, as a signer that holds it for one use.
	fn entropy_signer(&self) -> Result<EntropyRingVrfSigner, RingVrfSignerError> {
		let entropy = self
			.wallet
			.with_keys(self.session, |keys| Ok::<_, AuthorityError>(self.key.entropy(keys)))
			.map_err(|_| RingVrfSignerError::SessionEnded)?;
		Ok(EntropyRingVrfSigner::new(entropy?, self.vrf))
	}

	/// Fails with [`RingVrfSignerError::SessionEnded`] when the session the
	/// signer was built for is no longer the wallet's.
	fn require_session(&self) -> Result<(), RingVrfSignerError> {
		self.wallet
			.require_current_session(self.session)
			.map(drop)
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
