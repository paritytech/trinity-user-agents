//! [`TokenHolder`]: the person whose free tokens pay for unloads.

use std::sync::Arc;

use crate::{
	coinage::ledger::TokenId,
	runtime::{
		membership::RingSnapshot,
		personhood::{
			PersonhoodCollection, PersonhoodMembership, PersonhoodProofError, PersonhoodProver,
		},
	},
};

const FREE_TOKEN_CONTEXT_PREFIX: &[u8; 24] = b"pop:polkadot.net/coinftk";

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

	/// The alias that the chain lists once `token` is used.
	pub fn token_alias(&self, token: TokenId) -> Result<[u8; 32], PersonhoodProofError> {
		token_alias(&self.prover, token)
	}

	/// The proof that a person of the ring spends `token` on `message`.
	pub fn prove(&self, token: TokenId, message: &[u8]) -> Result<Vec<u8>, PersonhoodProofError> {
		let signer = self.prover.signer(self.collection)?;
		let context = free_token_context(token);
		Ok(self.ring.create_proof(signer.as_ref(), &context, message)?.proof)
	}
}

/// The alias that the chain lists once the person of `prover` used `token`.
pub fn token_alias(
	prover: &PersonhoodProver<'_>,
	token: TokenId,
) -> Result<[u8; 32], PersonhoodProofError> {
	Ok(prover.signer(token.collection)?.alias(&free_token_context(token))?)
}

/// The context of a person's free token in its period at its slot.
pub fn free_token_context(token: TokenId) -> [u8; 32] {
	let mut context = [0u8; 32];
	context[..24].copy_from_slice(FREE_TOKEN_CONTEXT_PREFIX);
	context[24..28].copy_from_slice(&token.period.to_le_bytes());
	context[28..].copy_from_slice(&token.slot.to_le_bytes());
	context
}
