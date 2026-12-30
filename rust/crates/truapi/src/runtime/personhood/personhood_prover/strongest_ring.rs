//! The search for the ring that a person proves their membership in, without reading its keys.

use futures::future::try_join_all;
use subxt::utils::H256;

use super::{PersonhoodCollection, PersonhoodProofError, PersonhoodProver};
use crate::runtime::membership::{
	MemberInclusion, MembersReadError, MembersReader, MembershipProofError,
};

/// A ring of a personhood collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonhoodRing {
	/// The collection.
	pub collection: PersonhoodCollection,
	/// The index of the ring in it.
	pub index: u32,
}

/// The block that a search reads, and how to read it.
#[derive(Clone, Copy)]
pub struct RingSearch<'a> {
	/// Reads the members pallet.
	pub members: &'a dyn MembersReader,
	/// The block.
	pub at: H256,
	/// How many keys one page of a ring lists.
	pub ring_page_size: u32,
}

impl PersonhoodProver<'_> {
	/// The ring that proves the person a member, in the strongest personhood collection that
	/// has one. None when no ring does, also while the root of the person's ring does not
	/// commit to their key yet.
	///
	/// Fails when one collection cannot be read. A member of People would otherwise count as a
	/// member of LitePeople only. [`Self::memberships`] leaves such a collection out, and reads
	/// all keys of each ring, which this search does not need.
	pub async fn find_strongest_ring(
		&self,
		search: RingSearch<'_>,
	) -> Result<Option<PersonhoodRing>, PersonhoodProofError> {
		let strongest_first = PersonhoodCollection::ALL;
		let rings = strongest_first.map(|collection| self.find_ring(collection, search));
		let found = try_join_all(rings).await?;
		Ok(found.into_iter().flatten().next())
	}

	/// The same in `collection` alone.
	async fn find_ring(
		&self,
		collection: PersonhoodCollection,
		search: RingSearch<'_>,
	) -> Result<Option<PersonhoodRing>, PersonhoodProofError> {
		// The person has no key for a collection that they never joined.
		let Some(signer) = self.keys.signer(collection) else { return Ok(None) };
		let key = [signer.member_key()?];
		let RingSearch { members, at, ring_page_size } = search;
		let inclusions = members
			.member_inclusions(self.people, at, collection.ring_collection(), &key)
			.await
			.map_err(|error| MembershipProofError::Read(MembersReadError::Chain(error)))?;
		let inclusion = inclusions.into_iter().flatten().next();
		Ok(match inclusion.filter(|inclusion| inclusion.is_in_root(ring_page_size)) {
			Some(MemberInclusion::Included { ring, .. }) => {
				Some(PersonhoodRing { collection, index: ring.ring_index })
			},
			Some(MemberInclusion::Onboarding | MemberInclusion::Suspended) | None => None,
		})
	}
}
