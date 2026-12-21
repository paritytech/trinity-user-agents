//! [`RingVrfSigner`]: the holder of a ring-VRF secret, which every membership
//! proof goes through.

use zeroize::Zeroizing;

use super::RingExponent;
use crate::{host_internal::sso_messages::RingVrfError, runtime::vrf::Vrf};

/// A member's public ring-VRF key, as a ring lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RingVrfPublicKey(pub [u8; 32]);

/// Holds one ring-VRF secret and proves with it. The secret never leaves the
/// implementation.
pub trait RingVrfSigner: Send + Sync {
	/// The public key this signer proves for.
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError>;

	/// The key's alias in `context`.
	fn alias(&self, context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError>;

	/// A proof over `message` in `context` that the key is one of `ring`, a
	/// ring of the size class `exponent`.
	fn create_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError>;

	/// Like [`Self::create_proof`], but one proof covers every context of
	/// `contexts`.
	fn create_multi_context_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError>;
}

/// A ring-VRF proof in one context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingVrfProof {
	/// The encoded proof.
	pub proof: Vec<u8>,
	/// The key's alias in the proof's context, which the proof reveals.
	pub alias: [u8; 32],
}

/// A ring-VRF proof covering several contexts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RingVrfMultiContextProof {
	/// The encoded proof.
	pub proof: Vec<u8>,
	/// The key's alias in each context, in their order.
	pub aliases: Vec<[u8; 32]>,
}

/// Why a signer could not use its secret.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum RingVrfSignerError {
	/// The wallet session or grant that holds the secret ended while the
	/// signer used it.
	#[error("the session that holds the ring-VRF key ended while it was in use")]
	SessionEnded,
	/// The ring-VRF operation failed, or its module did not load.
	#[error("the ring-VRF operation failed: {0}")]
	Vrf(RingVrfError),
}

impl From<RingVrfError> for RingVrfSignerError {
	fn from(error: RingVrfError) -> Self {
		Self::Vrf(error)
	}
}

/// A secret the caller holds directly: a coinage voucher, the CLI's keys or
/// a test's.
pub struct EntropyRingVrfSigner {
	entropy: Zeroizing<[u8; 32]>,
	vrf: Vrf,
}

impl EntropyRingVrfSigner {
	/// A signer for the key derived from `entropy`, proving through `vrf`.
	pub fn new(entropy: Zeroizing<[u8; 32]>, vrf: Vrf) -> Self {
		Self { entropy, vrf }
	}
}

impl RingVrfSigner for EntropyRingVrfSigner {
	fn member_key(&self) -> Result<RingVrfPublicKey, RingVrfSignerError> {
		Ok(RingVrfPublicKey(self.vrf.member(&self.entropy)?))
	}

	fn alias(&self, context: &[u8; 32]) -> Result<[u8; 32], RingVrfSignerError> {
		Ok(self.vrf.alias(&self.entropy, context)?)
	}

	fn create_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfProof, RingVrfSignerError> {
		let (member, members) = (self.member_key()?, raw_keys(ring));
		let domain = exponent.domain_size();
		let (proof, alias) =
			self.vrf.prove(&self.entropy, domain, &member.0, &members, context, message)?;
		Ok(RingVrfProof { proof, alias })
	}

	fn create_multi_context_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		let (member, members) = (self.member_key()?, raw_keys(ring));
		let domain = exponent.domain_size();
		let (proof, aliases) = self.vrf.prove_multi_context(
			&self.entropy,
			domain,
			&member.0,
			&members,
			contexts,
			message,
		)?;
		Ok(RingVrfMultiContextProof { proof, aliases })
	}
}

/// The ring's keys as `Vrf` takes them.
fn raw_keys(ring: &[RingVrfPublicKey]) -> Vec<[u8; 32]> {
	ring.iter().map(|key| key.0).collect()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
