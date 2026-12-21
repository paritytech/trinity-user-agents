//! [`RingVrfSigner`]: the holder of a ring-VRF secret, which every membership
//! proof goes through.

use zeroize::Zeroizing;

use super::RingExponent;
use crate::{
	host_internal::sso_messages::RingVrfError,
	runtime::vrf::{RingVrfPublicKey, Vrf},
};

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
#[derive(Debug)]
pub struct RingVrfProof {
	/// The encoded proof.
	pub proof: Vec<u8>,
	/// The key's alias in the proof's context, which the proof reveals.
	pub alias: [u8; 32],
}

/// A ring-VRF proof covering several contexts.
#[derive(Debug)]
pub struct RingVrfMultiContextProof {
	/// The encoded proof.
	pub proof: Vec<u8>,
	/// The key's alias in each context, in their order.
	pub aliases: Vec<[u8; 32]>,
}

/// The length of a single-context ring-VRF proof.
const SINGLE_CONTEXT_PROOF_LEN: usize = 785;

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
	/// The proof is not as long as a proof over its contexts, which a
	/// ring-VRF module that does not match the runtime produces.
	#[error("ring-VRF proof is {actual} bytes, expected {expected}")]
	InvalidProofLength {
		/// The proof's length in bytes.
		actual: usize,
		/// The length a proof over its contexts has.
		expected: usize,
	},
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
		let (member, domain) = (self.member_key()?, exponent.domain_size());
		let (proof, alias) =
			self.vrf.prove(&self.entropy, domain, &member, ring, context, message)?;
		require_proof_length(&proof, 1)?;
		Ok(RingVrfProof { proof, alias })
	}

	fn create_multi_context_proof(
		&self,
		ring: &[RingVrfPublicKey],
		exponent: RingExponent,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, RingVrfSignerError> {
		let (member, domain) = (self.member_key()?, exponent.domain_size());
		let (proof, aliases) = self.vrf.prove_multi_context(
			&self.entropy,
			domain,
			&member,
			ring,
			contexts,
			message,
		)?;
		require_proof_length(&proof, contexts.len())?;
		Ok(RingVrfMultiContextProof { proof, aliases })
	}
}

/// The length of a ring-VRF proof over `context_count` contexts: 785 bytes,
/// and 32 more for each context after the first.
fn expected_proof_length(context_count: usize) -> usize {
	SINGLE_CONTEXT_PROOF_LEN + 32 * context_count.saturating_sub(1)
}

/// Fails when `proof` is not as long as a proof over `context_count`
/// contexts, which a mismatched ring-VRF module would produce and the chain
/// would reject.
fn require_proof_length(proof: &[u8], context_count: usize) -> Result<(), RingVrfSignerError> {
	let expected = expected_proof_length(context_count);
	if proof.len() == expected {
		return Ok(());
	}
	Err(RingVrfSignerError::InvalidProofLength { actual: proof.len(), expected })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
