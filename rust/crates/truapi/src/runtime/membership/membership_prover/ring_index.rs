//! The search for a key's ring that does not read the keys of the ring.

use futures::{TryFutureExt, future::try_join};

use super::{MembershipProofError, MembershipProver, RingSelector};
use crate::runtime::membership::{
	CollectionMember, MemberInclusion, MembersReadError, RingVrfSigner,
};

impl MembershipProver {
	/// The index of the ring of `ring` whose root commits to the signer's key, or none when no
	/// root does. The key can have a place in a ring whose root is not built yet.
	///
	/// [`Self::member_ring`] also reads all keys of the ring. This one does not.
	pub async fn find_ring_index(
		&self,
		signer: &dyn RingVrfSigner,
		ring: RingSelector,
	) -> Result<Option<u32>, MembershipProofError> {
		let member = CollectionMember { collection: ring.collection, key: signer.member_key()? };
		let at = self.block_to_read(ring).await?;
		let members = [member];
		let read_inclusion = self.members.member_inclusions(ring.chain, at, &members);
		let read_page_size = self.members.page_size(ring.chain);
		let (inclusions, page_size) =
			try_join(read_inclusion.map_err(MembersReadError::from), read_page_size).await?;
		let inclusion = inclusions.into_iter().flatten().next();
		Ok(match inclusion.filter(|inclusion| inclusion.is_in_root(page_size)) {
			Some(MemberInclusion::Included { ring, .. }) => Some(ring.ring_index),
			Some(MemberInclusion::Onboarding | MemberInclusion::Suspended) | None => None,
		})
	}
}
