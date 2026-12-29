//! [`TokenHolder`]: the person whose free tokens pay for unloads.

use std::sync::Arc;

use crate::{
	coinage::tokens::TokenId,
	runtime::{
		membership::RingSnapshot,
		personhood::{
			PersonhoodCollection, PersonhoodMembership, PersonhoodProofError, PersonhoodProver,
		},
	},
};

/// The person in the ring of one collection. Every unload of a round shares it,
/// so the ring is read once.
#[derive(Clone)]
pub struct TokenHolder {
	prover: Arc<PersonhoodProver<'static>>,
	ring: Arc<RingSnapshot>,
}

impl TokenHolder {
	/// The person of `prover` in the ring of `collection` that holds them. None
	/// while no ring of the collection does.
	pub async fn find(
		prover: PersonhoodProver<'static>,
		collection: PersonhoodCollection,
	) -> Result<Option<Self>, PersonhoodProofError> {
		let memberships = prover.memberships(&[collection]).await?;
		let ring = memberships.into_iter().next().map(PersonhoodMembership::into_ring);
		Ok(ring.map(|ring| Self::in_ring(Arc::new(prover), ring)))
	}

	/// The person of `prover` in `ring`, a personhood ring that holds them.
	pub fn in_ring(prover: Arc<PersonhoodProver<'static>>, ring: RingSnapshot) -> Self {
		Self { prover, ring: Arc::new(ring) }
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
