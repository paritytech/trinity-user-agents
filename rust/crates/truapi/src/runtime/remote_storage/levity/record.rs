//! [`LevityRecord`]: what this device knows about a product's storage on
//! Levity.

use parity_scale_codec::{Decode, Encode};
use subxt::utils::H256;

/// A product's storage on Levity, kept in core storage.
///
/// Bulletin has no place for the root of a product's tree, so the record is
/// where the root lives, and only the device that wrote it finds it.
#[derive(Encode, Decode)]
pub struct LevityRecord {
	/// The root directory's content hash, or `None` before the first write.
	pub root: Option<H256>,
	/// The blobs Bulletin keeps for the product and until when. Blobs past
	/// their expiry are dropped on the next write.
	pub blobs: Vec<KeptBlob>,
	/// The plan the product set, if any.
	pub plan: Option<LevityPlan>,
}

/// One blob Bulletin keeps.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct KeptBlob {
	/// Its content hash.
	pub id: H256,
	/// Its size in bytes.
	pub size: u64,
	/// The Bulletin block at which it is no longer kept. Counted from the block
	/// its transaction was built on, so it is never later than the real one.
	pub expires_at: u32,
}

/// A free plan on Levity.
#[derive(Clone, Copy, Encode, Decode)]
pub struct LevityPlan {
	/// The most the product may store.
	pub bytes: u64,
	/// When the plan ends, in seconds since the Unix epoch.
	pub funded_until: u64,
}

impl LevityRecord {
	/// The record of a product that has stored nothing.
	pub fn new_empty() -> Self {
		Self { root: None, blobs: Vec::new(), plan: None }
	}

	/// Whether the product's plan, if it set one, has ended by `now`, in
	/// seconds since the Unix epoch.
	pub fn lapsed(&self, now: u64) -> bool {
		self.plan.is_some_and(|plan| plan.funded_until <= now)
	}

	/// Bytes Bulletin still keeps for the product at block `now`.
	pub fn used_bytes(&self, now: u32) -> u64 {
		self.blobs.iter().filter(|blob| blob.expires_at > now).map(|blob| blob.size).sum()
	}

	/// Record `kept`, dropping every blob that has expired by block `now`. A
	/// blob stored again keeps the later of its two expiries.
	pub fn keep(&mut self, kept: Vec<KeptBlob>, now: u32) {
		self.blobs.retain(|blob| blob.expires_at > now);
		for blob in kept {
			match self.blobs.iter_mut().find(|known| known.id == blob.id) {
				Some(known) => known.expires_at = known.expires_at.max(blob.expires_at),
				None => self.blobs.push(blob),
			}
		}
	}

	/// The blobs of `reachable` that expire before block `until`, so must be
	/// renewed for the tree to last that long. Blobs this device never stored
	/// are not known and not returned.
	pub fn due_for_renewal(&self, reachable: &[H256], until: u32) -> Vec<H256> {
		let mut due: Vec<H256> = self
			.blobs
			.iter()
			.filter(|blob| blob.expires_at < until && reachable.contains(&blob.id))
			.map(|blob| blob.id)
			.collect();
		due.sort();
		due.dedup();
		due
	}

	/// Record that `id` was renewed for `retention` more blocks.
	pub fn renewed(&mut self, id: H256, retention: u32) {
		if let Some(blob) = self.blobs.iter_mut().find(|blob| blob.id == id) {
			blob.expires_at = blob.expires_at.saturating_add(retention);
		}
	}
}
