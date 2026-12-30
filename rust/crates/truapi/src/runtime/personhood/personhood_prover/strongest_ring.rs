//! The search for the ring that a person proves their membership in.

use futures::future::try_join_all;
use subxt::utils::H256;

use super::{PersonhoodCollection, PersonhoodProofError, PersonhoodProver};
use crate::runtime::membership::RingSelector;

/// A ring of a personhood collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonhoodRing {
	/// The collection.
	pub collection: PersonhoodCollection,
	/// The index of the ring in it.
	pub index: u32,
}

impl PersonhoodProver<'_> {
	/// The ring that proves the person a member at the block `at`, in the strongest personhood
	/// collection that has one. None when no ring does, also while the root of the person's
	/// ring does not commit to their key yet.
	///
	/// Fails when one collection cannot be read. A member of People would otherwise count as a
	/// member of LitePeople only. [`Self::memberships`] leaves such a collection out, and reads
	/// all keys of each ring, which this does not need.
	pub async fn find_strongest_ring(
		&self,
		at: H256,
	) -> Result<Option<PersonhoodRing>, PersonhoodProofError> {
		let strongest_first = PersonhoodCollection::ALL;
		let rings = strongest_first.map(|collection| self.find_ring(collection, at));
		let found = try_join_all(rings).await?;
		Ok(found.into_iter().flatten().next())
	}

	/// The same in `collection` alone.
	async fn find_ring(
		&self,
		collection: PersonhoodCollection,
		at: H256,
	) -> Result<Option<PersonhoodRing>, PersonhoodProofError> {
		// The person has no key for a collection that they never joined.
		let Some(signer) = self.keys.signer(collection) else { return Ok(None) };
		let (chain, ring_collection) = (self.people, collection.ring_collection());
		let selector = RingSelector { chain, collection: ring_collection, at: Some(at) };
		let index = self.rings.find_ring_index(signer.as_ref(), selector).await?;
		Ok(index.map(|index| PersonhoodRing { collection, index }))
	}
}
