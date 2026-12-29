//! [`TokenHolder`]: the person whose free tokens pay for unloads.

use std::sync::Arc;

use crate::{
	coinage::tokens::TokenId,
	runtime::{
		membership::RingSnapshot,
		personhood::{PersonhoodProofError, PersonhoodProver},
	},
};

/// A person in a personhood ring. Every unload of a round shares it, so the ring is read
/// once.
#[derive(Clone)]
pub struct TokenHolder {
	prover: Arc<PersonhoodProver<'static>>,
	ring: Arc<RingSnapshot>,
}

impl TokenHolder {
	/// The person of `prover` in `ring`, a personhood ring that holds them.
	pub fn in_ring(prover: PersonhoodProver<'static>, ring: RingSnapshot) -> Self {
		Self { prover: Arc::new(prover), ring: Arc::new(ring) }
	}

	/// The ring that the proofs are made in.
	pub fn ring(&self) -> &RingSnapshot {
		&self.ring
	}

	/// The proof that a person of the ring spends `token` on `message`. The ring has to be
	/// one of the token's collection.
	pub fn prove(&self, token: TokenId, message: &[u8]) -> Result<Vec<u8>, PersonhoodProofError> {
		let signer = self.prover.signer(token.collection())?;
		Ok(self.ring.create_proof(signer.as_ref(), &token.context(), message)?.proof)
	}
}
