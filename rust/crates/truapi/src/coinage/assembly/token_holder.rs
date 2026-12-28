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
	collection: PersonhoodCollection,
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
		Ok(ring.map(|ring| Self::in_ring(Arc::new(prover), collection, ring)))
	}

	/// The person of `prover` in `ring`, a ring of `collection` that holds them.
	pub fn in_ring(
		prover: Arc<PersonhoodProver<'static>>,
		collection: PersonhoodCollection,
		ring: RingSnapshot,
	) -> Self {
		Self { prover, collection, ring: Arc::new(ring) }
	}

	/// The collection whose key signs.
	pub fn collection(&self) -> PersonhoodCollection {
		self.collection
	}

	/// The ring that the proofs are made in.
	pub fn ring(&self) -> &RingSnapshot {
		&self.ring
	}

	/// The proof that a person of the ring spends `token` on `message`.
	pub fn prove(&self, token: TokenId, message: &[u8]) -> Result<Vec<u8>, PersonhoodProofError> {
		let signer = self.prover.signer(self.collection)?;
		Ok(self.ring.create_proof(signer.as_ref(), &token.context(), message)?.proof)
	}
}
