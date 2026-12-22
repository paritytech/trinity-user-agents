//! [`MembersStorage`]: the members pallet of any chain, read at one block.

use std::sync::Arc;

use futures::future::try_join3;
use subxt::{
	ArcMetadata,
	client::OnlineClientAtBlock,
	config::SubstrateConfig,
	ext::{frame_decode::constants::decode_constant, scale_decode::IntoVisitor},
	storage::Address,
	utils::H256,
};

use super::{
	RingCollectionId, RingExponent, RingSnapshot, RingVrfPublicKey,
	members_entries::{
		MEMBERS_PALLET, MemberPosition, PAGE_EXPONENT_CONSTANT, collection_entry,
		member_position_entry, ring_keys_page_entry, ring_root_entry, ring_status_entry,
	},
};
use crate::chain::{StorageEntryName, StorageWatchError, WatchedStorage};

/// Reads of the members pallet. It reads storage and cuts a ring to the keys
/// its root commits to; it does not judge membership.
#[derive(Clone)]
pub struct MembersStorage {
	storage: Arc<dyn WatchedStorage>,
}

/// Why the members pallet could not be read.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum MembersReadError {
	/// The chain's runtime has no members pallet.
	#[error("the runtime of chain {chain:?} has no {MEMBERS_PALLET} pallet")]
	PalletMissing {
		/// The chain, by genesis.
		chain: H256,
	},
	/// The collection, or the ring's root, does not exist.
	#[error("collection {collection:?} has no ring {ring_index}")]
	RingNotFound {
		/// The collection read.
		collection: RingCollectionId,
		/// The ring read.
		ring_index: u32,
	},
	/// The ring's pages hold fewer keys than its root commits to.
	#[error(
		"ring {ring_index} of collection {collection:?} lists {found} keys, but its root \
		 commits to {included}"
	)]
	IncompleteRing {
		/// The collection read.
		collection: RingCollectionId,
		/// The ring read.
		ring_index: u32,
		/// The number of keys the root commits to.
		included: u32,
		/// The number of keys the pages hold.
		found: usize,
	},
	/// The chain could not be read, or its storage does not match the
	/// pallet's types.
	#[error(transparent)]
	Chain(#[from] StorageWatchError),
}

/// One ring of one chain, read at one block.
#[derive(Clone, Copy)]
struct RingAtBlock {
	chain: H256,
	at: H256,
	collection: RingCollectionId,
	ring_index: u32,
}

impl RingAtBlock {
	fn not_found(self) -> MembersReadError {
		MembersReadError::RingNotFound { collection: self.collection, ring_index: self.ring_index }
	}
}

/// What a ring's root commits to, besides its keys.
struct RingHeader {
	exponent: RingExponent,
	included: u32,
	revision: u32,
}

impl MembersStorage {
	/// Reads of the members pallet through `storage`.
	pub fn new(storage: Arc<dyn WatchedStorage>) -> Self {
		Self { storage }
	}

	/// The members pallet's index in the runtime of `chain`, at its finalized
	/// head.
	///
	/// Fails with [`MembersReadError::PalletMissing`] when the runtime has no
	/// such pallet.
	pub async fn members_pallet_index(&self, chain: H256) -> Result<u8, MembersReadError> {
		let client = self.client_at_finalized_head(chain).await?;
		client
			.metadata_ref()
			.pallet_by_name(MEMBERS_PALLET)
			.map(|pallet| pallet.call_index())
			.ok_or(MembersReadError::PalletMissing { chain })
	}

	/// The ring of `collection` that holds `member`, read at `at`.
	///
	/// `None` when the key is not placed in a ring: absent, still onboarding,
	/// or suspended.
	pub async fn member_ring_index(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		member: RingVrfPublicKey,
	) -> Result<Option<u32>, MembersReadError> {
		let key = (collection.0, member.0);
		let position = self.read_one(chain, at, &member_position_entry(), key).await?;
		Ok(position.and_then(MemberPosition::included_ring_index))
	}

	/// Ring `ring_index` of `collection` as its root commits to it, read at
	/// `at`.
	///
	/// Fails with [`MembersReadError::RingNotFound`] when the collection or
	/// the ring's root is absent, and with
	/// [`MembersReadError::IncompleteRing`] when the pages hold fewer keys
	/// than the root commits to.
	pub async fn read_ring_snapshot(
		&self,
		chain: H256,
		at: H256,
		collection: RingCollectionId,
		ring_index: u32,
	) -> Result<RingSnapshot, MembersReadError> {
		let ring = RingAtBlock { chain, at, collection, ring_index };
		let header = self.read_ring_header(ring).await?;
		let members = self.read_included_keys(ring, header.included).await?;
		let RingHeader { exponent, revision, .. } = header;
		Ok(RingSnapshot { collection, ring_index, revision, exponent, members, at })
	}

	async fn read_ring_header(&self, ring: RingAtBlock) -> Result<RingHeader, MembersReadError> {
		let RingAtBlock { chain, at, collection, ring_index } = ring;
		let ring_key = (collection.0, ring_index);
		let (collections, statuses, roots) =
			(collection_entry(), ring_status_entry(), ring_root_entry());
		let read_collection = self.read_one(chain, at, &collections, (collection.0,));
		let read_status = self.read_one(chain, at, &statuses, ring_key);
		let read_root = self.read_one(chain, at, &roots, ring_key);
		let (collection, status, root) = try_join3(read_collection, read_status, read_root).await?;
		let (Some(collection), Some(status), Some(root)) = (collection, status, root) else {
			return Err(ring.not_found());
		};
		let included = status.included;
		Ok(RingHeader { exponent: collection.ring_size, included, revision: root.revision })
	}

	/// The first `included` keys of the ring, read from every page that holds
	/// them in one request.
	async fn read_included_keys(
		&self,
		ring: RingAtBlock,
		included: u32,
	) -> Result<Vec<RingVrfPublicKey>, MembersReadError> {
		if included == 0 {
			return Ok(Vec::new());
		}
		let page_size = self.page_size(ring).await?;
		let pages: Vec<([u8; 32], u32, u32)> = (0..included.div_ceil(page_size))
			.map(|page| (ring.collection.0, ring.ring_index, page))
			.collect();
		let entry = ring_keys_page_entry();
		let read = self.storage.read_entries_at(ring.chain, ring.at, &entry, &pages).await?;
		let keys = read.into_iter().flatten().flat_map(|page| page.0).map(RingVrfPublicKey);
		cut_to_included(ring, keys.collect(), included)
	}

	/// How many keys one `RingKeys` page of `ring` holds, under the runtime
	/// of the block the ring is read at.
	async fn page_size(&self, ring: RingAtBlock) -> Result<u32, MembersReadError> {
		let metadata = self.metadata_at(ring.chain, ring.at).await?;
		let exponent = decode_constant(
			MEMBERS_PALLET,
			PAGE_EXPONENT_CONSTANT,
			&*metadata,
			metadata.types(),
			RingExponent::into_visitor(),
		)
		.map_err(|error| page_exponent_mismatch(error.to_string()))?;
		Ok(exponent.ring_capacity())
	}

	/// The metadata of the runtime that produced block `at`, which a read of
	/// no storage keys returns.
	async fn metadata_at(&self, chain: H256, at: H256) -> Result<ArcMetadata, MembersReadError> {
		let no_keys = Vec::new();
		let snapshot = self.storage.read_raw_keys_at(chain, at, no_keys).await;
		Ok(snapshot.map_err(StorageWatchError::from)?.metadata)
	}

	async fn client_at_finalized_head(
		&self,
		chain: H256,
	) -> Result<OnlineClientAtBlock<SubstrateConfig>, MembersReadError> {
		let client = self.storage.client_at_finalized_head(chain).await;
		client.map_err(|failure| StorageWatchError::from(failure).into())
	}

	/// The value of `key` under `address`, read at `at`.
	async fn read_one<A>(
		&self,
		chain: H256,
		at: H256,
		address: &A,
		key: A::KeyParts,
	) -> Result<Option<A::Value>, StorageWatchError>
	where
		A: Address,
		A::KeyParts: Clone,
	{
		let values = self.storage.read_entries_at(chain, at, address, &[key]).await?;
		Ok(values.into_iter().next().flatten())
	}
}

/// The first `included` of `keys`, or an error when there are fewer.
fn cut_to_included(
	ring: RingAtBlock,
	mut keys: Vec<RingVrfPublicKey>,
	included: u32,
) -> Result<Vec<RingVrfPublicKey>, MembersReadError> {
	let included_keys = usize::try_from(included).expect("a u32 fits in usize on every target");
	if keys.len() < included_keys {
		let RingAtBlock { collection, ring_index, .. } = ring;
		let found = keys.len();
		return Err(MembersReadError::IncompleteRing { collection, ring_index, included, found });
	}
	keys.truncate(included_keys);
	Ok(keys)
}

/// The error for a page-size constant the runtime does not declare as the
/// pallet's `RingExponent`.
fn page_exponent_mismatch(reason: String) -> MembersReadError {
	let entry = StorageEntryName {
		pallet: MEMBERS_PALLET.to_owned(),
		entry: PAGE_EXPONENT_CONSTANT.to_owned(),
	};
	StorageWatchError::Incompatible { entry, reason }.into()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
