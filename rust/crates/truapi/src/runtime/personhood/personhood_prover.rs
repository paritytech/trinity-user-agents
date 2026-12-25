//! [`PersonhoodProver`]: which personhood collections a person can prove
//! membership in, with the keys of one wallet session or fixed keys.

use subxt::utils::H256;
use tracing::{debug, warn};
use zeroize::Zeroizing;

use super::PersonhoodCollection;
use crate::runtime::{
	membership::{
		EntropyRingVrfSigner, MembersReadError, MembershipProofError, MembershipProver,
		RingSelector, RingSnapshot, RingVrfSigner, RingVrfSignerError,
	},
	vrf::{self, Vrf},
};

/// Why a personhood membership could not be found or proved.
#[derive(Debug, thiserror::Error, derive_more::From)]
#[must_use]
pub enum PersonhoodProofError {
	/// The keys hold no secret for `collection`.
	#[error("the keys hold no personhood secret for the {collection} collection")]
	NoKey {
		/// The collection asked for.
		collection: PersonhoodCollection,
	},
	/// The collection's ring could not be read or proved in.
	#[error(transparent)]
	#[from(MembershipProofError, RingVrfSignerError)]
	Membership(MembershipProofError),
}

impl PersonhoodProofError {
	/// Whether the session the keys belong to ended, which no other
	/// collection can be read without.
	fn ends_the_session(&self) -> bool {
		matches!(
			self,
			Self::Membership(MembershipProofError::Signer(RingVrfSignerError::SessionEnded))
		)
	}
}

/// A fixed collection key supplied by standalone CLI operations.
#[derive(Clone)]
pub struct CollectionCandidate {
	/// Collection to look for membership in.
	pub collection: PersonhoodCollection,
	/// Ring-VRF entropy for this collection.
	pub entropy: [u8; 32],
}

/// The personhood secrets a [`PersonhoodProver`] proves with.
pub trait PersonhoodKeys: Send + Sync {
	/// A signer for the key of `collection`, or `None` when these keys hold
	/// no secret for it.
	fn signer(&self, collection: PersonhoodCollection) -> Option<Box<dyn RingVrfSigner + '_>>;
}

/// Finds the personhood collections whose ring holds the person's key, on
/// the People chain.
///
/// Built for one call, around the keys of the session the call began under.
pub struct PersonhoodProver<'a> {
	rings: MembershipProver,
	people: H256,
	keys: Box<dyn PersonhoodKeys + 'a>,
}

/// A personhood collection the person can prove membership in: the ring
/// that holds the key, and the signer of that key.
///
/// Only [`PersonhoodProver`] builds one, so the ring always belongs to the
/// collection and holds the signer's key.
pub struct PersonhoodMembership<'a> {
	collection: PersonhoodCollection,
	ring: RingSnapshot,
	signer: Box<dyn RingVrfSigner + 'a>,
}

impl<'a> PersonhoodProver<'a> {
	/// A prover that reads the rings of the People chain with genesis
	/// `people` through `rings`, and proves with `keys`.
	pub fn new(rings: MembershipProver, people: H256, keys: Box<dyn PersonhoodKeys + 'a>) -> Self {
		Self { rings, people, keys }
	}

	/// The collections of `collections` whose ring, at the People chain's
	/// best head, holds the person's key, in the order given.
	///
	/// A collection the person is not in, or one the chain does not run, is
	/// left out. A collection that cannot be read, or whose ring does not
	/// commit to the key yet, is left out too, unless every collection fails,
	/// which returns the first failure. A session that ends returns at once.
	pub async fn memberships(
		&self,
		collections: &[PersonhoodCollection],
	) -> Result<Vec<PersonhoodMembership<'_>>, PersonhoodProofError> {
		let mut search = MembershipSearch::default();
		for &collection in collections {
			let found = self.membership(collection).await.map_err(PersonhoodProofError::from);
			search.record(collection, found)?;
		}
		search.into_memberships()
	}

	/// The signer of the person's key in `collection`.
	///
	/// Fails with [`PersonhoodProofError::NoKey`] when the keys hold no
	/// secret for `collection`.
	pub fn signer(
		&self,
		collection: PersonhoodCollection,
	) -> Result<Box<dyn RingVrfSigner + '_>, PersonhoodProofError> {
		self.keys.signer(collection).ok_or(PersonhoodProofError::NoKey { collection })
	}

	/// The membership in `collection`, or `None` when the person has none.
	async fn membership(
		&self,
		collection: PersonhoodCollection,
	) -> Result<Option<PersonhoodMembership<'_>>, MembershipProofError> {
		let Some(signer) = self.keys.signer(collection) else {
			return Ok(None);
		};
		let selector =
			RingSelector { chain: self.people, collection: collection.ring_collection(), at: None };
		match self.rings.member_ring(signer.as_ref(), selector).await {
			Ok(ring) => Ok(Some(PersonhoodMembership { collection, ring, signer })),
			Err(error) if shows_no_membership(&error) => {
				debug!(%collection, %error, "the person holds no membership in this collection");
				Ok(None)
			},
			Err(error) => Err(error),
		}
	}
}

/// Whether `error` answers that the person is not a member, rather than that
/// the chain could not tell.
fn shows_no_membership(error: &MembershipProofError) -> bool {
	matches!(
		error,
		MembershipProofError::NotMember { .. } |
			MembershipProofError::Read(MembersReadError::PalletMissing { .. })
	)
}

/// The memberships found so far over several collections, and the first
/// collection that could not be read.
#[derive(Default)]
struct MembershipSearch<'m> {
	found: Vec<PersonhoodMembership<'m>>,
	first_failure: Option<PersonhoodProofError>,
}

impl<'m> MembershipSearch<'m> {
	/// Adds what reading `collection` gave. Fails at once when the session
	/// ended, because no other collection can be read without it.
	fn record(
		&mut self,
		collection: PersonhoodCollection,
		result: Result<Option<PersonhoodMembership<'m>>, PersonhoodProofError>,
	) -> Result<(), PersonhoodProofError> {
		match result {
			Ok(membership) => self.found.extend(membership),
			Err(error) if error.ends_the_session() => return Err(error),
			Err(error) => self.remember_failure(collection, error),
		}
		Ok(())
	}

	fn remember_failure(&mut self, collection: PersonhoodCollection, error: PersonhoodProofError) {
		warn!(%collection, %error, "could not resolve this collection");
		self.first_failure.get_or_insert(error);
	}

	/// The memberships found, or the first failure when every collection
	/// failed: an outage must not read as "no personhood".
	fn into_memberships(self) -> Result<Vec<PersonhoodMembership<'m>>, PersonhoodProofError> {
		if self.found.is_empty() &&
			let Some(failure) = self.first_failure
		{
			return Err(failure);
		}
		Ok(self.found)
	}
}

impl PersonhoodMembership<'_> {
	/// The collection the person proves membership in, which callers name in
	/// the extrinsic they build from this membership.
	pub fn collection(&self) -> PersonhoodCollection {
		self.collection
	}

	/// The ring of the collection whose root holds the key.
	pub fn ring(&self) -> &RingSnapshot {
		&self.ring
	}

	/// [`Self::ring`] without the signer, for a caller that keeps the keys itself.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn into_ring(self) -> RingSnapshot {
		self.ring
	}

	/// The signer of the key.
	pub fn signer(&self) -> &dyn RingVrfSigner {
		self.signer.as_ref()
	}

	/// The proof over `message` in `context` that the person's key is in
	/// [`Self::ring`].
	pub fn create_proof(
		&self,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<Vec<u8>, PersonhoodProofError> {
		Ok(self.ring.create_proof(self.signer.as_ref(), context, message)?.proof)
	}

	/// Like [`Self::create_proof`], but one proof covers every context of
	/// `contexts`.
	pub fn create_multi_context_proof(
		&self,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<Vec<u8>, PersonhoodProofError> {
		let signer = self.signer.as_ref();
		Ok(self.ring.create_multi_context_proof(signer, contexts, message)?.proof)
	}
}

/// Personhood secrets the caller holds directly, as the CLI and live tests
/// do.
pub struct FixedPersonhoodKeys {
	candidates: Vec<CollectionCandidate>,
	vrf: Vrf,
}

impl FixedPersonhoodKeys {
	/// Keys for each collection of `candidates`, once the ring-VRF module is
	/// loaded.
	pub async fn load(candidates: Vec<CollectionCandidate>) -> Result<Self, PersonhoodProofError> {
		let vrf = vrf::load().await.map_err(RingVrfSignerError::Vrf)?;
		Ok(Self { candidates, vrf })
	}
}

impl PersonhoodKeys for FixedPersonhoodKeys {
	fn signer(&self, collection: PersonhoodCollection) -> Option<Box<dyn RingVrfSigner + '_>> {
		let candidate =
			self.candidates.iter().find(|candidate| candidate.collection == collection)?;
		let entropy = Zeroizing::new(candidate.entropy);
		Some(Box::new(EntropyRingVrfSigner::new(entropy, self.vrf)))
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub mod testing;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
