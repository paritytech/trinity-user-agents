//! An in-memory storage provider that answers the requests
//! [`ProviderClient`](super::super::provider::ProviderClient) sends, with real
//! chunk trees, MMR commitments and proofs. It holds the test product's key,
//! as another device of the user would, to commit roots of its own.

use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use parity_scale_codec::Encode;
use parking_lot::Mutex;
use polkadot_ckb_merkle_mountain_range::{self as mmr, MMRStoreReadOps, MMRStoreWriteOps};
use serde_json::{Value, json};
use subxt::utils::H256;

use super::super::{
	cipher::BlobCipher,
	format::{CHUNK_SIZE, DirectoryEntry, DirectoryNode, EntryType},
	proofs::{BucketMerge, MmrLeaf, hash_children, hash_leaf},
};
use crate::platform::{
	RemoteStorageHost, RemoteStoragePlanReview, StorageProviderMethod, StorageProviderRequest,
	StorageProviderResponse,
};
use truapi::latest::GenericError;

/// Chunks one `/read` answers at most, so reads page as against a real
/// provider.
const MAX_CHUNKS_PER_READ: usize = 2;

enum Node {
	Chunk(Vec<u8>),
	Internal(H256, H256),
}

#[derive(Default)]
struct State {
	nodes: HashMap<H256, Node>,
	leaves: Vec<MmrLeaf>,
	/// Commitment reads left before another device commits.
	commits_by_another_device_after: Option<usize>,
	/// Whether another device commits after every commitment read.
	another_device_always_commits: bool,
	corrupt_reads: bool,
	requests: Vec<(String, Option<String>)>,
}

/// The fake provider.
pub struct FakeProvider {
	state: Mutex<State>,
	cipher: BlobCipher,
}

impl Default for FakeProvider {
	fn default() -> Self {
		let cipher = BlobCipher::new(*super::key().encryption_key());
		Self { state: Mutex::default(), cipher }
	}
}

impl FakeProvider {
	/// Another device commits once, after `reads` more commitment reads.
	pub fn another_device_commits_after(&self, reads: usize) {
		self.state.lock().commits_by_another_device_after = Some(reads);
	}

	/// Another device commits after every commitment read.
	pub fn another_device_always_commits(&self) {
		self.state.lock().another_device_always_commits = true;
	}

	/// Flip a bit in every chunk `/read` serves.
	pub fn corrupt_reads(&self) {
		self.state.lock().corrupt_reads = true;
	}

	/// Leaves committed so far.
	pub fn leaf_count(&self) -> usize {
		self.state.lock().leaves.len()
	}

	/// `METHOD /path` of every request so far, with its `Authorization`
	/// header.
	pub fn requests(&self) -> Vec<(String, Option<String>)> {
		self.state.lock().requests.clone()
	}
}

#[async_trait::async_trait]
impl RemoteStorageHost for FakeProvider {
	async fn request(
		&self,
		request: StorageProviderRequest,
	) -> Result<StorageProviderResponse, GenericError> {
		let mut state = self.state.lock();
		let path_and_query =
			request.url.strip_prefix("http://provider/").expect("the test's base URL");
		let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
		let query: HashMap<&str, &str> =
			query.split('&').filter_map(|pair| pair.split_once('=')).collect();
		let authorization = request
			.headers
			.iter()
			.find(|(name, _)| name == "Authorization")
			.map(|(_, value)| value.clone());
		state.requests.push((format!("{} /{path}", request.method), authorization));
		let body: Value = if request.body.is_empty() {
			Value::Null
		} else {
			serde_json::from_slice(&request.body).unwrap()
		};
		let answer = match (request.method, path) {
			(StorageProviderMethod::Put, "node") => state.put_node(&body),
			(StorageProviderMethod::Post, "commit") => Some(state.commit(&body)),
			(StorageProviderMethod::Get, "commitment") => state.commitment(&self.cipher),
			(StorageProviderMethod::Get, "mmr_proof") => Some(state.mmr_proof(&query)),
			(StorageProviderMethod::Get, "read") => state.read(&query),
			_ => None,
		};
		Ok(match answer {
			Some(answer) => {
				StorageProviderResponse { status: 200, body: answer.to_string().into_bytes() }
			},
			None => StorageProviderResponse { status: 404, body: b"not found".to_vec() },
		})
	}

	async fn confirm_plan(&self, _review: RemoteStoragePlanReview) -> Result<bool, GenericError> {
		Ok(true)
	}
}

impl State {
	fn put_node(&mut self, body: &Value) -> Option<Value> {
		let hash = h256(&body["hash"]);
		let node = match (body["data"].as_str(), body["children"].as_array()) {
			(Some(data), None) => {
				let data = BASE64.decode(data).unwrap();
				assert_eq!(hash_leaf(&data), hash, "a chunk is uploaded under its own hash");
				Node::Chunk(data)
			},
			(None, Some(children)) => {
				let (left, right) = (h256(&children[0]), h256(&children[1]));
				assert!(
					self.nodes.contains_key(&left) && self.nodes.contains_key(&right),
					"children are uploaded before their parent"
				);
				assert_eq!(
					hash_children(left, right),
					hash,
					"a node is uploaded under its own hash"
				);
				Node::Internal(left, right)
			},
			_ => return None,
		};
		self.nodes.insert(hash, node);
		Some(json!({ "stored": true }))
	}

	fn commit(&mut self, body: &Value) -> Value {
		for root in body["data_roots"].as_array().unwrap() {
			self.append_leaf(h256(root));
		}
		self.commitment_json()
	}

	fn append_leaf(&mut self, data_root: H256) {
		let data_size: u64 = self.chunks(data_root).iter().map(|chunk| chunk.len() as u64).sum();
		let total_size = self.leaves.last().map_or(0, |leaf| leaf.total_size) + data_size;
		self.leaves.push(MmrLeaf { leaf_version: 1, data_root, data_size, total_size });
	}

	fn commitment(&mut self, cipher: &BlobCipher) -> Option<Value> {
		if self.leaves.is_empty() {
			return None;
		}
		let answer = self.commitment_json();
		let another_device_commits = match &mut self.commits_by_another_device_after {
			Some(0) => {
				self.commits_by_another_device_after = None;
				true
			},
			Some(reads) => {
				*reads -= 1;
				false
			},
			None => self.another_device_always_commits,
		};
		if another_device_commits {
			self.commit_from_another_device(cipher);
		}
		Some(answer)
	}

	/// Commit a root with one more file, `/from-another-device-<n>`, as
	/// another device writing the same bucket would.
	fn commit_from_another_device(&mut self, cipher: &BlobCipher) {
		let last = self.leaves.last().unwrap().data_root;
		let sealed = self.chunks(last).concat();
		let mut root = DirectoryNode::from_blob(&cipher.open(&sealed).unwrap()).unwrap();
		let name = format!("from-another-device-{}", self.leaves.len());
		root.upsert_child(
			DirectoryEntry::try_new(&name, EntryType::File, H256::zero(), 0, 0).unwrap(),
		)
		.unwrap();
		let blob = cipher.seal(&root.to_blob()).unwrap();
		let cid = hash_leaf(&blob);
		self.nodes.insert(cid, Node::Chunk(blob));
		self.append_leaf(cid);
	}

	fn commitment_json(&self) -> Value {
		json!({
			"bucket_id": 7,
			"mmr_root": format!("{:?}", self.mmr_root()),
			"start_seq": 0,
			"leaf_count": self.leaves.len(),
			"leaf_indices": [],
			"provider_signature": format!("0x01{}", "00".repeat(64)),
		})
	}

	fn mmr_root(&self) -> H256 {
		let store = LeafStore::default();
		let mut tree = mmr::MMR::<H256, BucketMerge, &LeafStore>::new(0, &store);
		for leaf in &self.leaves {
			tree.push(hash_leaf(&leaf.encode())).unwrap();
		}
		tree.get_root().unwrap()
	}

	fn mmr_proof(&self, query: &HashMap<&str, &str>) -> Value {
		let leaf_count: usize = query["leaf_count"].parse().unwrap();
		let leaf_index: u64 = query["leaf_index"].parse().unwrap();
		let store = LeafStore::default();
		let mut tree = mmr::MMR::<H256, BucketMerge, &LeafStore>::new(0, &store);
		for leaf in &self.leaves[..leaf_count] {
			tree.push(hash_leaf(&leaf.encode())).unwrap();
		}
		let proof = tree.gen_proof(vec![mmr::leaf_index_to_pos(leaf_index)]).unwrap();
		let leaf = &self.leaves[leaf_index as usize];
		json!({
			"leaf": {
				"leaf_version": leaf.leaf_version,
				"data_root": format!("{:?}", leaf.data_root),
				"data_size": leaf.data_size,
				"total_size": leaf.total_size,
			},
			"items": proof.proof_items().iter().map(|item| format!("{item:?}")).collect::<Vec<_>>(),
		})
	}

	fn read(&self, query: &HashMap<&str, &str>) -> Option<Value> {
		let data_root = query["data_root"].parse::<H256>().unwrap();
		let offset: usize = query["offset"].parse().unwrap();
		let length: usize = query["length"].parse().unwrap();
		let chunks = self.chunks(data_root);
		if chunks.is_empty() {
			return None;
		}
		let hashes: Vec<H256> = chunks.iter().map(|chunk| hash_leaf(chunk)).collect();
		let start = offset / CHUNK_SIZE;
		let end = (offset + length)
			.div_ceil(CHUNK_SIZE)
			.min(chunks.len())
			.min(start + MAX_CHUNKS_PER_READ);
		let served: Vec<Value> = (start..end)
			.map(|index| {
				let mut data = chunks[index].clone();
				if self.corrupt_reads {
					data[0] ^= 1;
				}
				json!({
					"hash": format!("{:?}", hash_leaf(&data)),
					"data": BASE64.encode(&data),
					"proof": merkle_proof(&hashes, index).iter().map(|hash| format!("{hash:?}")).collect::<Vec<_>>(),
				})
			})
			.collect();
		Some(json!({ "start_chunk": start, "chunk_count": chunks.len(), "chunks": served }))
	}

	/// The chunks under `root`, in order.
	fn chunks(&self, root: H256) -> Vec<Vec<u8>> {
		match self.nodes.get(&root) {
			Some(Node::Chunk(data)) => vec![data.clone()],
			Some(Node::Internal(left, right)) => {
				let mut chunks = self.chunks(*left);
				chunks.extend(self.chunks(*right));
				chunks
			},
			None => Vec::new(),
		}
	}
}

/// The sibling hashes from leaf `index` up to the root of the tree over
/// `hashes`, where an odd last node moves up unchanged.
fn merkle_proof(hashes: &[H256], index: usize) -> Vec<H256> {
	let mut level = hashes.to_vec();
	let mut position = index;
	let mut proof = Vec::new();
	while level.len() > 1 {
		if position != level.len() - 1 || level.len().is_multiple_of(2) {
			proof.push(level[position ^ 1]);
		}
		level = level
			.chunks(2)
			.map(
				|pair| {
					if let [left, right] = pair { hash_children(*left, *right) } else { pair[0] }
				},
			)
			.collect();
		position /= 2;
	}
	proof
}

fn h256(value: &Value) -> H256 {
	value.as_str().unwrap().parse().unwrap()
}

/// MMR nodes by position.
#[derive(Default)]
struct LeafStore {
	nodes: Mutex<HashMap<u64, H256>>,
}

impl MMRStoreReadOps<H256> for &LeafStore {
	fn get_elem(&self, position: u64) -> mmr::Result<Option<H256>> {
		Ok(self.nodes.lock().get(&position).copied())
	}
}

impl MMRStoreWriteOps<H256> for &LeafStore {
	fn append(&mut self, position: u64, elements: Vec<H256>) -> mmr::Result<()> {
		let mut nodes = self.nodes.lock();
		for (offset, element) in (0..).zip(elements) {
			nodes.insert(position + offset, element);
		}
		Ok(())
	}
}
