//! [`PersonhoodProver`]: which personhood collections a person can prove
//! membership in, with the keys of one wallet session or fixed keys.

use subxt::utils::H256;
use tracing::{debug, warn};
use zeroize::Zeroizing;

use super::{
	CollectionCandidate, StatementAllowanceError, collection::PersonhoodCollection,
	proof::ProofError, slot::SlotError,
};
use crate::runtime::{
	authority::AuthorityError,
	membership::{
		EntropyRingVrfSigner, MembersReadError, MembershipProofError, MembershipProver,
		RingSelector, RingSnapshot, RingVrfSigner, RingVrfSignerError,
	},
	vrf::{self, Vrf},
};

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
pub struct PersonhoodMembership<'a> {
	/// The collection the person proves membership in, which callers name in
	/// the extrinsic they build from this membership.
	pub collection: PersonhoodCollection,
	/// The ring of the collection whose root holds the key.
	pub ring: RingSnapshot,
	/// The signer of the key.
	pub signer: Box<dyn RingVrfSigner + 'a>,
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
	/// left out. A collection that cannot be read is left out too, unless
	/// every collection fails, which returns the first failure. A session
	/// that ends returns at once.
	pub async fn memberships(
		&self,
		collections: &[PersonhoodCollection],
	) -> Result<Vec<PersonhoodMembership<'_>>, StatementAllowanceError> {
		let mut search = MembershipSearch::default();
		for &collection in collections {
			let found = self.membership(collection).await.map_err(StatementAllowanceError::from);
			search.record(collection, found)?;
		}
		search.into_memberships()
	}

	/// The signer of the person's key in `collection`.
	///
	/// Fails with [`SlotError::NoCollectionMembership`] when the keys hold no
	/// secret for `collection`.
	pub fn signer(
		&self,
		collection: PersonhoodCollection,
	) -> Result<Box<dyn RingVrfSigner + '_>, StatementAllowanceError> {
		self.keys
			.signer(collection)
			.ok_or_else(|| SlotError::NoCollectionMembership.into())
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
			MembershipProofError::Read(
				MembersReadError::RingNotFound { .. } | MembersReadError::PalletMissing { .. }
			)
	)
}

/// The memberships found so far over several collections, and the first
/// collection that could not be read.
#[derive(Default)]
struct MembershipSearch<'m> {
	found: Vec<PersonhoodMembership<'m>>,
	first_failure: Option<StatementAllowanceError>,
}

impl<'m> MembershipSearch<'m> {
	/// Adds what reading `collection` gave. Fails at once when the session
	/// ended, because no other collection can be read without it.
	fn record(
		&mut self,
		collection: PersonhoodCollection,
		result: Result<Option<PersonhoodMembership<'m>>, StatementAllowanceError>,
	) -> Result<(), StatementAllowanceError> {
		match result {
			Ok(membership) => self.found.extend(membership),
			Err(error @ StatementAllowanceError::Authority(_)) => return Err(error),
			Err(error) => self.remember_failure(collection, error),
		}
		Ok(())
	}

	fn remember_failure(
		&mut self,
		collection: PersonhoodCollection,
		error: StatementAllowanceError,
	) {
		warn!(%collection, %error, "could not resolve this collection");
		self.first_failure.get_or_insert(error);
	}

	/// The memberships found, or the first failure when every collection
	/// failed: an outage must not read as "no personhood".
	fn into_memberships(self) -> Result<Vec<PersonhoodMembership<'m>>, StatementAllowanceError> {
		if self.found.is_empty() &&
			let Some(failure) = self.first_failure
		{
			return Err(failure);
		}
		Ok(self.found)
	}
}

impl PersonhoodMembership<'_> {
	/// The proof over `message` in `context` that the person's key is in
	/// [`Self::ring`].
	pub fn create_proof(
		&self,
		context: &[u8; 32],
		message: &[u8],
	) -> Result<Vec<u8>, StatementAllowanceError> {
		Ok(self.ring.create_proof(self.signer.as_ref(), context, message)?.proof)
	}

	/// Like [`Self::create_proof`], but one proof covers every context of
	/// `contexts`.
	pub fn create_multi_context_proof(
		&self,
		contexts: &[[u8; 32]],
		message: &[u8],
	) -> Result<Vec<u8>, StatementAllowanceError> {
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
	pub async fn load(
		candidates: Vec<CollectionCandidate>,
	) -> Result<Self, StatementAllowanceError> {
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

impl From<RingVrfSignerError> for StatementAllowanceError {
	fn from(error: RingVrfSignerError) -> Self {
		match error {
			RingVrfSignerError::SessionEnded => Self::Authority(AuthorityError::Disconnected),
			RingVrfSignerError::Vrf(error) => ProofError::Vrf(error.to_string()).into(),
			RingVrfSignerError::InvalidProofLength { actual, expected } => {
				ProofError::InvalidProofLength { actual, expected }.into()
			},
		}
	}
}

impl From<MembershipProofError> for StatementAllowanceError {
	fn from(error: MembershipProofError) -> Self {
		match error {
			MembershipProofError::Signer(error) => error.into(),
			other => Self::Membership(other),
		}
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod testing;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub use testing::{fixed_prover, lone_membership};
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
