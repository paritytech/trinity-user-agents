//! The hashes and proofs of a Capacity bucket: the Merkle tree over a blob's
//! chunks, and the bucket MMR over its blobs.
//!
//! The rules are web3-storage's `storage-primitives`: a leaf hashes as
//! `blake2_256(0x00 ++ data)`, an internal node as `blake2_256(0x01 ++ left ++
//! right)`, an odd last node of a level moves up unchanged, and MMR peaks bag
//! from right to left as `blake2_256(0x02 ++ peak ++ rest)`.

use parity_scale_codec::{Decode, Encode};
use polkadot_ckb_merkle_mountain_range::{
	self as mmr,
	helper::{get_peaks, pos_height_in_tree},
};
use serde::Deserialize;
use subxt::utils::H256;

const LEAF_PREFIX: u8 = 0x00;
const NODE_PREFIX: u8 = 0x01;
const PEAK_PREFIX: u8 = 0x02;

/// Hash a Merkle leaf: a chunk or an MMR leaf.
pub fn hash_leaf(data: &[u8]) -> H256 {
	let mut preimage = Vec::with_capacity(1 + data.len());
	preimage.push(LEAF_PREFIX);
	preimage.extend_from_slice(data);
	H256(sp_crypto_hashing::blake2_256(&preimage))
}

/// Hash two children into an internal Merkle node.
pub fn hash_children(left: H256, right: H256) -> H256 {
	hash_pair(NODE_PREFIX, left, right)
}

fn hash_pair(prefix: u8, left: H256, right: H256) -> H256 {
	let mut data = [0u8; 65];
	data[0] = prefix;
	data[1..33].copy_from_slice(left.as_bytes());
	data[33..].copy_from_slice(right.as_bytes());
	H256(sp_crypto_hashing::blake2_256(&data))
}

/// An internal node of a chunk tree, which a provider stores by its hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MerkleNode {
	/// Left child hash.
	pub left: H256,
	/// Right child hash.
	pub right: H256,
}

/// Root of the tree over `leaf_hashes`. No leaves give the zero hash and one
/// leaf gives that leaf.
pub fn merkle_root(leaf_hashes: &[H256]) -> H256 {
	merkle_tree(leaf_hashes).0
}

/// Root and internal nodes of the tree over `leaf_hashes`. Nodes come children
/// before parents, the order a provider accepts them in.
pub fn merkle_tree(leaf_hashes: &[H256]) -> (H256, Vec<MerkleNode>) {
	if leaf_hashes.is_empty() {
		return (H256::zero(), Vec::new());
	}
	let mut level = leaf_hashes.to_vec();
	let mut nodes = Vec::new();
	while level.len() > 1 {
		let mut next = Vec::with_capacity(level.len().div_ceil(2));
		for pair in level.chunks(2) {
			match *pair {
				[left, right] => {
					nodes.push(MerkleNode { left, right });
					next.push(hash_children(left, right));
				},
				[odd] => next.push(odd),
				_ => unreachable!("chunks(2) yields one or two hashes"),
			}
		}
		level = next;
	}
	(level[0], nodes)
}

/// Whether the sibling hashes in `proof` link `leaf_hash` at leaf `index` of a
/// tree of `leaf_count` leaves to `root`.
///
/// `leaf_count` must come from data the verifier trusts, such as a manifest,
/// otherwise a proof for another index can verify.
pub fn verify_merkle_proof(
	leaf_hash: H256,
	index: u64,
	leaf_count: u64,
	proof: &[H256],
	root: &H256,
) -> bool {
	if index >= leaf_count {
		return false;
	}
	let mut current = leaf_hash;
	let mut current_index = index;
	let mut width = leaf_count;
	let mut siblings = proof.iter();
	while width > 1 {
		if current_index != width - 1 || width.is_multiple_of(2) {
			let Some(&sibling) = siblings.next() else {
				return false;
			};
			current = if current_index % 2 == 1 {
				hash_children(sibling, current)
			} else {
				hash_children(current, sibling)
			};
		}
		current_index /= 2;
		width = width.div_ceil(2);
	}
	siblings.next().is_none() && current == *root
}

/// The range of leaves a bucket's MMR covers and its root, as the provider
/// signs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode, Deserialize)]
pub struct Commitment {
	/// Root of the MMR over the covered leaves.
	pub mmr_root: H256,
	/// Sequence number of the first covered leaf.
	pub start_seq: u64,
	/// Number of covered leaves.
	pub leaf_count: u64,
}

/// One leaf of a bucket's MMR: a committed blob.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode, Deserialize)]
pub struct MmrLeaf {
	/// Leaf format version.
	pub leaf_version: u8,
	/// Data root of the blob.
	pub data_root: H256,
	/// Size of the blob in bytes.
	pub data_size: u64,
	/// Bytes committed to the bucket up to and including this leaf.
	pub total_size: u64,
}

/// A leaf of a bucket's MMR and the proof that it is in a commitment.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MmrProof {
	/// The proven leaf.
	pub leaf: MmrLeaf,
	/// The peaks left of the leaf's peak, the siblings up to its peak, then one
	/// hash of the bagged peaks to its right.
	pub items: Vec<H256>,
}

impl MmrProof {
	/// Whether this proves leaf `leaf_index`, counted from `start_seq`, of
	/// `commitment`. `commitment.leaf_count` fixes the MMR's shape, so a proof
	/// for another leaf or another MMR size fails.
	pub fn verifies(&self, leaf_index: u64, commitment: &Commitment) -> bool {
		if leaf_index >= commitment.leaf_count || commitment.leaf_count > u64::MAX / 2 {
			return false;
		}
		let mmr_size = mmr::leaf_index_to_mmr_size(commitment.leaf_count - 1);
		let leaf_position = mmr::leaf_index_to_pos(leaf_index);
		// The library also accepts proofs with fewer or more items for the peaks
		// right of the leaf's peak, so the item count is checked first.
		if Some(self.items.len()) != mmr_proof_len(leaf_position, mmr_size) {
			return false;
		}
		let leaf = (leaf_position, hash_leaf(&self.leaf.encode()));
		mmr::MerkleProof::<H256, BucketMerge>::new(mmr_size, self.items.clone())
			.verify(commitment.mmr_root, vec![leaf])
			.unwrap_or(false)
	}
}

/// Items in the proof of the leaf at `leaf_position` of an MMR of `mmr_size`
/// nodes: one per peak to the left, one per level of the leaf's peak, and one
/// for the peaks to the right.
fn mmr_proof_len(leaf_position: u64, mmr_size: u64) -> Option<usize> {
	let peaks = get_peaks(mmr_size);
	let peak = peaks.iter().position(|position| *position >= leaf_position)?;
	let height = usize::from(pos_height_in_tree(peaks[peak]));
	Some(peak + height + usize::from(peak + 1 < peaks.len()))
}

/// Merges MMR nodes the way a bucket's MMR does.
pub struct BucketMerge;

impl mmr::Merge for BucketMerge {
	type Item = H256;

	fn merge(left: &H256, right: &H256) -> mmr::Result<H256> {
		Ok(hash_children(*left, *right))
	}

	/// The library bags peaks from right to left and passes the right-hand
	/// value first.
	fn merge_peaks(right: &H256, left: &H256) -> mmr::Result<H256> {
		Ok(hash_pair(PEAK_PREFIX, *left, *right))
	}
}
