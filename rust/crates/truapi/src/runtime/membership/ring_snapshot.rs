//! One ring of a collection as its root commits to it.

use subxt::{ext::scale_decode::DecodeAsType, utils::H256};

use super::{
	MembershipProofError, RingVrfMultiContextProof, RingVrfProof, RingVrfPublicKey, RingVrfSigner,
};
use crate::runtime::vrf;

/// A collection of the members pallet, by its 32-byte identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RingCollectionId(pub [u8; 32]);

/// The size class of a collection's rings, as `Members.Collections` stores it.
///
/// These are the only sizes `verifiable` proves in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, DecodeAsType)]
pub enum RingExponent {
	/// Rings of up to 255 keys.
	R2e9 = 9,
	/// Rings of up to 767 keys.
	R2e10 = 10,
	/// Rings of up to 16,127 keys.
	R2e14 = 14,
}

impl RingExponent {
	/// The proof domain size `verifiable` takes for rings of this size.
	pub fn domain_size(self) -> u32 {
		match self {
			Self::R2e9 => vrf::DOMAIN_2E11,
			Self::R2e10 => vrf::DOMAIN_2E12,
			Self::R2e14 => vrf::DOMAIN_2E16,
		}
	}

	/// The power of two that names this size class: 9 for [`Self::R2e9`].
	pub fn power(self) -> u32 {
		self as u32
	}

	/// How many keys a ring of this size holds: `2^e - 257`, as the pallet's
	/// `RingExponent::ring_capacity` computes it. The 257 is the padding the
	/// ring-VRF implementation needs:
	/// <https://github.com/paritytech/individuality-community/blob/9a964d1a3d6346a4e15bdfd352fc43a877b95d1d/support/src/traits/reality.rs#L56-L57>
	pub fn ring_capacity(self) -> u32 {
		(1 << self.power()) - 257
	}
}

/// One ring as its current root commits to it, read at one block.
#[derive(Debug, PartialEq, Eq)]
pub struct RingSnapshot {
	/// The collection the ring belongs to.
	pub collection: RingCollectionId,
	/// The ring's index within its collection.
	pub ring_index: u32,
	/// The revision of the ring's root, which a proof names.
	pub revision: u32,
	/// The size class of the collection's rings.
	pub exponent: RingExponent,
	/// The keys the root commits to, in ring order.
	pub members: Vec<RingVrfPublicKey>,
	/// The block the ring was read at.
	pub at: H256,
}

impl RingSnapshot {
	/// A proof over `message` in `context` that the signer's key is one of
	/// [`Self::members`].
	///
	/// Fails with [`MembershipProofError::NotMember`] when the ring does not
	/// hold the key, without asking the signer to prove.
	pub fn create_proof(
		&self,
		signer: &dyn RingVrfSigner,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfProof, MembershipProofError> {
		self.require_member(signer.member_key()?)?;
		Ok(signer.create_proof(&self.members, self.exponent, context, message)?)
	}

	/// Like [`Self::create_proof`], but one proof covers every context of
	/// `contexts`.
	pub fn create_multi_context_proof(
		&self,
		signer: &dyn RingVrfSigner,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<RingVrfMultiContextProof, MembershipProofError> {
		self.require_member(signer.member_key()?)?;
		Ok(signer.create_multi_context_proof(&self.members, self.exponent, contexts, message)?)
	}

	/// Fails with [`MembershipProofError::NotMember`] unless the ring holds
	/// `member`.
	pub fn require_member(&self, member: RingVrfPublicKey) -> Result<(), MembershipProofError> {
		if self.members.contains(&member) {
			return Ok(());
		}
		Err(MembershipProofError::NotMember { member, collection: self.collection })
	}
}
