//! A scripted People chain that serves members-pallet storage, for tests of
//! the membership reader and of the code built on it.

use std::sync::{Arc, Mutex};

use futures::executor::block_on;
use parity_scale_codec::Encode;
use sp_crypto_hashing::twox_128;
use subxt::utils::H256;
use verifiable::{
	GenerateVerifiable,
	ring::{
		RingDomainSize, StaticChunk,
		ark_vrf::ring::SrsLookup,
		bandersnatch::{BandersnatchSha512Ell2, BandersnatchVrfVerifiable},
		ring_verifier_builder_params,
	},
};
use zeroize::Zeroizing;

use super::{
	EntropyRingVrfSigner, MembersStorage, MembershipProver, RingCollectionId, RingVrfPublicKey,
	RingVrfSigner,
};
use crate::{
	chain::{Node, method_count, serve},
	chain_runtime::ChainRuntime,
	runtime::{
		key_hash::{blake2_128_concat, twox_64_concat},
		vrf,
	},
	test_support::{PEOPLE_METADATA_WITH_CLEAR, ScriptedProvider},
};

/// The scripted chain's genesis.
pub const GENESIS: H256 = H256([0xab; 32]);

/// The scripted chain's best block, where reads without a block go.
pub const BEST_BLOCK: u64 = 5;

/// A collection the tests store rings in.
pub const COLLECTION: RingCollectionId = RingCollectionId([0xc0; 32]);

/// How many keys a `RingKeys` page holds on the scripted chain, whose
/// `MaxFlexibleRingExponent` is `R2e9`.
pub const PAGE_SIZE: usize = 255;

/// A raw storage entry: its full key and its SCALE value.
pub type RawEntry = (Vec<u8>, Vec<u8>);

/// A People chain at block 5, block 3 finalized, serving the storage the
/// tests store.
pub struct MembersChain {
	node: Arc<Mutex<Node>>,
	provider: Arc<ScriptedProvider>,
	chain: ChainRuntime,
}

impl MembersChain {
	/// A chain that stores nothing yet.
	pub fn empty() -> Self {
		let mut node = Node::new(3, BEST_BLOCK);
		node.metadata = PEOPLE_METADATA_WITH_CLEAR;
		let (node, provider, chain) = serve(node);
		Self { node, provider, chain }
	}

	/// How many requests of the JSON-RPC method `method` the chain was sent.
	pub fn request_count(&self, method: &str) -> usize {
		method_count(&self.provider, method)
	}

	/// Makes every view function return `value`.
	pub fn answer_view_functions(&self, value: impl Encode) {
		let mut node = self.node.lock().expect("the scripted node is not poisoned");
		node.view_function_value = value.encode();
	}

	/// The reader over this chain.
	pub fn storage(&self) -> MembersStorage {
		MembersStorage::new(Arc::new(self.chain.clone()))
	}

	/// The chain's runtime, for a test that wraps its heads.
	pub fn runtime(&self) -> ChainRuntime {
		self.chain.clone()
	}

	/// The prover over this chain, reading the best head from it.
	pub fn prover(&self) -> MembershipProver {
		MembershipProver::new(Arc::new(self.storage()), Arc::new(self.chain.clone()))
	}

	/// The hash of block `number`.
	pub fn block_hash(&self, number: u64) -> H256 {
		self.node.lock().expect("the scripted node is not poisoned").block_hash(number)
	}

	/// Stores `entries` at block `number`.
	pub fn store(&self, number: u64, entries: Vec<RawEntry>) {
		let mut node = self.node.lock().expect("the scripted node is not poisoned");
		node.store_at_block(number, entries);
	}
}

/// The `Members.Members` entry placing `member` in ring `ring_index`.
pub fn included_member(member: RingVrfPublicKey, ring_index: u32) -> RawEntry {
	included_member_in_collection(COLLECTION, member, ring_index)
}

/// The `Members.Members` entry placing `member` in ring `ring_index` of
/// `collection`.
pub fn included_member_in_collection(
	collection: RingCollectionId,
	member: RingVrfPublicKey,
	ring_index: u32,
) -> RawEntry {
	member_at_position(collection, member, RingPosition { ring_index, page: 0, position: 0 })
}

/// The position of a key in a ring.
#[derive(Clone, Copy)]
pub struct RingPosition {
	pub ring_index: u32,
	pub page: u32,
	pub position: u32,
}

/// The `Members.Members` entry putting `member` of `collection` at `position_in_ring`.
pub fn member_at_position(
	collection: RingCollectionId,
	member: RingVrfPublicKey,
	position_in_ring: RingPosition,
) -> RawEntry {
	let RingPosition { ring_index, page, position } = position_in_ring;
	(member_key(collection, member), (1u8, ring_index, page, position).encode())
}

/// The `Members.Members` entry of `member` while it onboards.
pub fn onboarding_member(member: RingVrfPublicKey) -> RawEntry {
	let (queue_page, queued_at) = (0u32, 0u64);
	(member_key(COLLECTION, member), (0u8, queue_page, queued_at).encode())
}

/// The `Members.Members` entry of a suspended `member`.
pub fn suspended_member(member: RingVrfPublicKey) -> RawEntry {
	(member_key(COLLECTION, member), 2u8.encode())
}

/// Every entry of ring `ring_index` holding `keys` on pages of
/// [`PAGE_SIZE`], whose root commits to the first `included` of them.
pub fn ring(ring_index: u32, keys: &[RingVrfPublicKey], included: u32) -> Vec<RawEntry> {
	ring_in_collection(COLLECTION, ring_index, keys, included)
}

/// Like [`ring`], for ring `ring_index` of `collection`.
pub fn ring_in_collection(
	collection: RingCollectionId,
	ring_index: u32,
	keys: &[RingVrfPublicKey],
	included: u32,
) -> Vec<RawEntry> {
	let ring = RingKey { collection, ring_index };
	let header = ring_header_entries(ring, keys.len(), included);
	let pages = keys.chunks(PAGE_SIZE).zip(0u32..);
	let page_entries = pages.map(|(page_keys, page)| ring_page_entry(ring, page, page_keys));
	header.into_iter().chain(page_entries).collect()
}

/// The collection, status and root entries of ring `ring_index`, without
/// its pages.
pub fn ring_header(ring_index: u32, total: usize, included: u32) -> Vec<RawEntry> {
	ring_header_entries(RingKey { collection: COLLECTION, ring_index }, total, included)
}

/// The status entry of ring `ring_index`, which has been full with `total`
/// keys since `immutable_since` and whose root is not built yet.
pub fn full_ring_without_root(ring_index: u32, total: u32, immutable_since: u64) -> RawEntry {
	let (ring, included) = (RingKey { collection: COLLECTION, ring_index }, 0u32);
	(ring_map_key("RingKeysStatus", ring), (total, included, Some(immutable_since)).encode())
}

/// One ring of one collection, as the entries of the tests key it.
#[derive(Clone, Copy)]
struct RingKey {
	collection: RingCollectionId,
	ring_index: u32,
}

fn ring_header_entries(ring: RingKey, total: usize, included: u32) -> Vec<RawEntry> {
	let total = u32::try_from(total).expect("a test ring fits in u32");
	let collection = collection_with_exponent(ring.collection, 9);
	vec![collection, ring_status(ring, total, included), ring_root(ring)]
}

/// The `Members.Collections` entry of `collection`, with rings of size class
/// `2^exponent`.
fn collection_with_exponent(collection: RingCollectionId, exponent: u8) -> RawEntry {
	let (local_owner, owner_account, flexible_mode, no_delay) = (1u8, [0u8; 32], 1u8, 0u8);
	let value = (local_owner, owner_account, flexible_mode, exponent, no_delay).encode();
	(map_key("Collections", collection.0.to_vec()), value)
}

/// The `Members.RingKeysStatus` entry of `ring`.
fn ring_status(ring: RingKey, total: u32, included: u32) -> RawEntry {
	let no_immutable_since = 0u8;
	(ring_map_key("RingKeysStatus", ring), (total, included, no_immutable_since).encode())
}

/// The `Members.Root` entry of `ring`, at [`RING_REVISION`].
fn ring_root(ring: RingKey) -> RawEntry {
	let value = ([0u8; 288], RING_REVISION, [0u8; 848]);
	(ring_map_key("Root", ring), value.encode())
}

/// The revision every ring root in these tests is at.
pub const RING_REVISION: u32 = 7;

/// The `Members.RingKeys` entry of `page` of ring `ring_index`.
pub fn ring_page(ring_index: u32, page: u32, keys: &[RingVrfPublicKey]) -> RawEntry {
	ring_page_entry(RingKey { collection: COLLECTION, ring_index }, page, keys)
}

fn ring_page_entry(ring: RingKey, page: u32, keys: &[RingVrfPublicKey]) -> RawEntry {
	let raw_keys: Vec<[u8; 32]> = keys.iter().map(|key| key.0).collect();
	let hashed = [ring_hashed_key(ring), twox_64_concat(&page.encode())].concat();
	(map_key("RingKeys", hashed), raw_keys.encode())
}

/// `count` distinct keys, the first one `0x01..`.
pub fn distinct_keys(count: usize) -> Vec<RingVrfPublicKey> {
	(0..count).map(distinct_key).collect()
}

fn distinct_key(index: usize) -> RingVrfPublicKey {
	let seed = u64::try_from(index + 1).expect("a test key index fits in u64");
	let mut key = [0u8; 32];
	key[..8].copy_from_slice(&seed.to_le_bytes());
	RingVrfPublicKey(key)
}

fn member_key(collection: RingCollectionId, member: RingVrfPublicKey) -> Vec<u8> {
	map_key("Members", [collection.0.as_slice(), &blake2_128_concat(&member.0)].concat())
}

fn ring_map_key(entry: &str, ring: RingKey) -> Vec<u8> {
	map_key(entry, ring_hashed_key(ring))
}

/// The collection, under `Identity`, then the ring index under
/// `Blake2_128Concat`.
fn ring_hashed_key(ring: RingKey) -> Vec<u8> {
	[ring.collection.0.as_slice(), &blake2_128_concat(&ring.ring_index.encode())].concat()
}

fn map_key(entry: &str, hashed_key: Vec<u8>) -> Vec<u8> {
	[twox_128(b"Members").to_vec(), twox_128(entry.as_bytes()).to_vec(), hashed_key].concat()
}

/// A signer for the real key derived from `entropy`.
pub fn signer_with_entropy(entropy: [u8; 32]) -> EntropyRingVrfSigner {
	let vrf = block_on(vrf::load()).expect("native builds link the ring-VRF operations");
	EntropyRingVrfSigner::new(Zeroizing::new(entropy), vrf)
}

/// A signer for the real key derived from entropy `[seed; 32]`.
pub fn entropy_signer(seed: u8) -> EntropyRingVrfSigner {
	signer_with_entropy([seed; 32])
}

/// The real public keys of [`entropy_signer`] for each of `seeds`.
pub fn entropy_keys(seeds: &[u8]) -> Vec<RingVrfPublicKey> {
	seeds
		.iter()
		.map(|seed| entropy_signer(*seed).member_key().expect("a member key"))
		.collect()
}

/// The members commitment a verifier builds from `ring`, in `domain`.
pub fn ring_members(
	domain: RingDomainSize,
	ring: &[RingVrfPublicKey],
) -> <BandersnatchVrfVerifiable as GenerateVerifiable>::Members {
	let builder = ring_verifier_builder_params::<BandersnatchSha512Ell2>(domain);
	let lookup = |range: core::ops::Range<usize>| {
		(&builder)
			.lookup(range)
			.map(|chunks| chunks.into_iter().map(StaticChunk).collect())
			.ok_or(())
	};
	let mut members = BandersnatchVrfVerifiable::start_members(domain);
	BandersnatchVrfVerifiable::push_members(&mut members, ring.iter().map(|key| key.0), lookup)
		.expect("the ring fits the domain");
	BandersnatchVrfVerifiable::finish_members(members)
}

/// The alias that `proof` reveals in `context`, once it verifies over `message`
/// in a ring of the smallest size class with the keys of `ring`.
pub fn verified_alias(
	ring: &[RingVrfPublicKey],
	context: &[u8; 32],
	message: &[u8],
	proof: &[u8],
) -> Option<[u8; 32]> {
	let domain = RingDomainSize::Domain11;
	let members = ring_members(domain, ring);
	let proof = proof.to_vec().try_into().expect("the proof fits its bound");
	BandersnatchVrfVerifiable::validate(domain, &proof, &members, context, message).ok()
}
