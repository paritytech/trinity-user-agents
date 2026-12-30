//! [`MembershipProver`]: finds the ring that holds a signer's key and proves
//! membership in it.

#[cfg(not(target_arch = "wasm32"))]
mod ring_index;

use std::sync::Arc;

use subxt::utils::H256;
use truapi::latest::{RingLocation, RingLocationJunction};

use super::{
	MembersReadError, MembersReader, MembersStorage, RingCollectionId, RingSnapshot, RingVrfProof,
	RingVrfPublicKey, RingVrfSigner, RingVrfSignerError,
};
use crate::{
	Spawner,
	chain::{ChainHeads, StorageWatchError},
	chain_runtime::{ChainRuntime, HostChainProvider, RuntimeFailure},
	host_internal::sso_messages::RingVrfError,
	platform::ChainProvider,
	runtime::AuthorityError,
};

/// Finds a member's ring on any chain that runs the members pallet, and
/// proves membership in it through the member's [`RingVrfSigner`].
#[derive(Clone)]
pub struct MembershipProver {
	members: Arc<dyn MembersReader>,
	heads: Arc<dyn ChainHeads>,
}

/// The collection a proof is for, and the block its ring is read at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingSelector {
	/// The genesis of the chain that runs the members pallet.
	pub chain: H256,
	/// The collection to prove membership of.
	pub collection: RingCollectionId,
	/// The block to read the ring at, or `None` for the chain's best head.
	pub at: Option<H256>,
}

/// A key the members pallet placed in a ring, at the block it was read at.
struct PlacedMember {
	at: H256,
	member: RingVrfPublicKey,
	ring_index: u32,
}

/// A membership proof with the ring it was made in, which a verifier needs.
#[derive(Debug)]
pub struct RingVrfMembershipProof {
	/// The proof and the alias it reveals.
	pub proof: RingVrfProof,
	/// The index of the ring the proof was made in.
	pub ring_index: u32,
	/// The revision of that ring's root.
	pub ring_revision: u32,
}

/// Why a membership proof could not be made.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum MembershipProofError {
	/// No ring root of `collection` commits to `member`.
	#[error("no ring of collection {collection:?} holds key {member:?}")]
	NotMember {
		/// The key that was looked for.
		member: RingVrfPublicKey,
		/// The collection looked in.
		collection: RingCollectionId,
	},
	/// The members pallet placed the key in ring `ring_index`, but the
	/// ring's root does not commit to it yet. A later attempt can succeed.
	#[error("ring {ring_index} of collection {collection:?} has no root that holds the key yet")]
	RootPending {
		/// The collection the key is placed in.
		collection: RingCollectionId,
		/// The ring the key is placed in.
		ring_index: u32,
	},
	/// The ring location names no collection, or a pallet other than the
	/// chain's members pallet.
	#[error("the ring location names no collection of the chain's members pallet")]
	UnknownRingLocation,
	/// The members pallet could not be read.
	#[error(transparent)]
	Read(#[from] MembersReadError),
	/// The signer could not use its secret.
	#[error(transparent)]
	Signer(#[from] RingVrfSignerError),
}

impl From<MembershipProofError> for RingVrfError {
	fn from(error: MembershipProofError) -> Self {
		use MembershipProofError::*;
		match error {
			NotMember { .. } | RootPending { .. } => Self::NotMember,
			UnknownRingLocation => Self::RingNotFound,
			Read(error) => error.into(),
			Signer(RingVrfSignerError::Vrf(error)) => error,
			Signer(RingVrfSignerError::SessionEnded) => AuthorityError::Disconnected.into(),
			Signer(error @ RingVrfSignerError::InvalidProofLength { .. }) => {
				Self::Unknown { reason: error.to_string() }
			},
		}
	}
}

impl From<MembersReadError> for RingVrfError {
	fn from(error: MembersReadError) -> Self {
		use MembersReadError::*;
		match error {
			PalletMissing { .. } | RingNotFound { .. } => Self::RingNotFound,
			error @ (IncompleteRing { .. } | Chain(_)) => {
				Self::Unknown { reason: error.to_string() }
			},
		}
	}
}

impl MembershipProver {
	/// A prover that reads rings through `members` and finds the best head
	/// through `heads`.
	pub fn new(members: Arc<dyn MembersReader>, heads: Arc<dyn ChainHeads>) -> Self {
		Self { members, heads }
	}

	/// A prover that reads storage and heads through `chain`.
	pub fn over_chain(chain: &ChainRuntime) -> Self {
		let members = MembersStorage::new(Arc::new(chain.clone()));
		Self::new(Arc::new(members), Arc::new(chain.clone()))
	}

	/// A prover that reads chains through a host's `provider`.
	pub fn from_provider(provider: Arc<dyn ChainProvider>, spawner: Spawner) -> Self {
		let chain = ChainRuntime::new(Arc::new(HostChainProvider::new(provider)), spawner);
		Self::over_chain(&chain)
	}

	/// The members pallet's index in the runtime of `chain`, which a product
	/// ring location names.
	pub async fn members_pallet_index(&self, chain: H256) -> Result<u8, MembershipProofError> {
		Ok(self.members.members_pallet_index(chain).await?)
	}

	/// The ring a product's `location` names, read at the best head.
	///
	/// Fails with [`MembershipProofError::UnknownRingLocation`] when the
	/// location names no collection, or a pallet instance other than the
	/// chain's members pallet.
	pub async fn ring_selector(
		&self,
		location: &RingLocation,
	) -> Result<RingSelector, MembershipProofError> {
		let collection = self.require_known_ring_location(location).await?;
		Ok(RingSelector { chain: H256(location.chain_id), collection, at: None })
	}

	/// Checks that a product's `location` names a collection of its chain's
	/// members pallet, and returns that collection.
	///
	/// Fails with [`MembershipProofError::UnknownRingLocation`] when the
	/// location names no collection, or a pallet instance other than the
	/// chain's members pallet.
	pub async fn require_known_ring_location(
		&self,
		location: &RingLocation,
	) -> Result<RingCollectionId, MembershipProofError> {
		let collection =
			location_collection(location).ok_or(MembershipProofError::UnknownRingLocation)?;
		let pallet_index = self.members.members_pallet_index(H256(location.chain_id)).await?;
		match location_pallet_instance(location) {
			Some(instance) if instance != pallet_index => {
				Err(MembershipProofError::UnknownRingLocation)
			},
			_ => Ok(collection),
		}
	}

	/// The ring of `ring` whose root commits to the signer's key, to prove
	/// in once or many times.
	///
	/// Fails with [`MembershipProofError::NotMember`] when the members pallet
	/// places the key in no ring, and with
	/// [`MembershipProofError::RootPending`] when it places the key in a ring
	/// whose root does not commit to it yet.
	pub async fn member_ring(
		&self,
		signer: &dyn RingVrfSigner,
		ring: RingSelector,
	) -> Result<RingSnapshot, MembershipProofError> {
		let member = signer.member_key()?;
		let at = self.block_to_read(ring).await?;
		let not_member = MembershipProofError::NotMember { member, collection: ring.collection };
		let found = self.members.member_ring_index(ring.chain, at, ring.collection, member).await?;
		let placed = PlacedMember { at, member, ring_index: found.ok_or(not_member)? };
		self.ring_committing_to(ring, placed).await
	}

	/// The ring the members pallet placed `placed.member` in, once its root
	/// commits to the key.
	async fn ring_committing_to(
		&self,
		ring: RingSelector,
		placed: PlacedMember,
	) -> Result<RingSnapshot, MembershipProofError> {
		let PlacedMember { at, member, ring_index } = placed;
		let pending = MembershipProofError::RootPending { collection: ring.collection, ring_index };
		let read = self.members.read_ring_snapshot(ring.chain, at, ring.collection, ring_index);
		let snapshot = match read.await {
			Err(MembersReadError::RingNotFound { .. }) => return Err(pending),
			read => read?,
		};
		if !snapshot.members.contains(&member) {
			return Err(pending);
		}
		Ok(snapshot)
	}

	/// A proof over `message` in `context` that the signer's key is in a
	/// ring of `ring`, with that ring's index and revision.
	pub async fn create_ring_vrf_proof(
		&self,
		signer: &dyn RingVrfSigner,
		ring: RingSelector,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<RingVrfMembershipProof, MembershipProofError> {
		let snapshot = self.member_ring(signer, ring).await?;
		let proof = snapshot.create_proof(signer, context, message)?;
		let (ring_index, ring_revision) = (snapshot.ring_index, snapshot.revision);
		Ok(RingVrfMembershipProof { proof, ring_index, ring_revision })
	}

	async fn block_to_read(&self, ring: RingSelector) -> Result<H256, MembershipProofError> {
		if let Some(at) = ring.at {
			return Ok(at);
		}
		let heads = self.heads.heads(ring.chain).await.map_err(chain_failure)?;
		Ok(heads.best.hash)
	}
}

/// The collection `location` names, when it names a 32-byte one.
fn location_collection(location: &RingLocation) -> Option<RingCollectionId> {
	let collection = location.junctions.iter().find_map(|junction| match junction {
		RingLocationJunction::CollectionId(value) => Some(value),
		RingLocationJunction::PalletInstance(_) => None,
	})?;
	collection.as_slice().try_into().ok().map(RingCollectionId)
}

/// The pallet instance `location` names, if any.
fn location_pallet_instance(location: &RingLocation) -> Option<u8> {
	location.junctions.iter().find_map(|junction| match junction {
		RingLocationJunction::PalletInstance(index) => Some(*index),
		RingLocationJunction::CollectionId(_) => None,
	})
}

fn chain_failure(failure: RuntimeFailure) -> MembershipProofError {
	MembersReadError::from(StorageWatchError::from(failure)).into()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
