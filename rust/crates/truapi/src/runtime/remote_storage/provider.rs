//! [`ProviderClient`]: a Capacity storage provider's HTTP API, reached through
//! the host's [`RemoteStorageHost`].
//!
//! The requests and responses follow web3-storage's provider node
//! (`crates/providers/http`). Every request that names a bucket carries the
//! `Web3Storage <public key>:<signature>:<unix seconds>` header the provider
//! authenticates bucket members with.

use std::{ops::Range, sync::Arc};

use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use parity_scale_codec::{Decode, Encode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use subxt::utils::{AccountId32, H256, MultiSignature};

use super::{
	format::CHUNK_SIZE,
	key::RemoteStorageKey,
	proofs::{Commitment, MerkleNode, MmrProof, hash_leaf, merkle_tree, verify_merkle_proof},
};
use crate::{
	platform::{RemoteStorageHost, StorageProviderMethod, StorageProviderRequest},
	unix_time::current_unix_secs,
};

/// A commitment the provider signed: what binds it to the bucket's data until
/// the next on-chain checkpoint. Kept in core storage as its SCALE encoding.
#[derive(Clone, Debug, PartialEq, Eq, Encode)]
pub struct SignedCommitment {
	/// The commitment.
	pub commitment: Commitment,
	/// The provider's signature over the commitment payload.
	pub signature: MultiSignature,
}

/// Terms a provider signed for a new agreement, which the bucket owner
/// redeems on chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedTerms {
	/// Most bytes the agreement stores.
	pub max_bytes: u64,
	/// Agreement duration in blocks from activation.
	pub duration: u32,
	/// Price per byte per block.
	pub price_per_byte: u128,
	/// Last block the terms can be redeemed at.
	pub valid_until: u32,
	/// The owner's agreement nonce the terms are for.
	pub nonce: u64,
	/// The provider's signature over the terms.
	pub signature: MultiSignature,
}

impl SignedTerms {
	/// What redeeming the terms costs: every byte for the whole duration.
	pub fn price(&self) -> u128 {
		self.price_per_byte
			.saturating_mul(u128::from(self.max_bytes))
			.saturating_mul(u128::from(self.duration))
	}
}

/// What a bucket owner asks a provider to sign terms for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermsRequest {
	/// Most bytes the agreement stores.
	pub max_bytes: u64,
	/// Agreement duration in blocks from activation.
	pub duration: u32,
	/// The price per byte per block the owner accepts.
	pub price_per_byte: u128,
	/// The owner's next agreement nonce.
	pub nonce: u64,
}

/// Why a provider request failed.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum ProviderError {
	/// The host could not reach the provider.
	#[display("provider unreachable: {reason}")]
	Unreachable {
		/// Why.
		reason: String,
	},
	/// The provider answered with an error status.
	#[display("{request} answered {status}: {body}")]
	Status {
		/// The request, such as `POST /commit`.
		request: Endpoint,
		/// The HTTP status.
		status: u16,
		/// The response body, which carries the provider's error code.
		body: String,
	},
	/// The provider's answer is not what the request expects.
	#[display("{request} answered unreadably: {reason}")]
	InvalidResponse {
		/// The request.
		request: Endpoint,
		/// What is wrong with the answer.
		reason: String,
	},
	/// The provider served data whose proof did not verify.
	#[display("the provider served data that does not verify")]
	VerificationFailed,
}

/// A provider route: its method and path under the provider URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display("{method} /{path}")]
pub struct Endpoint {
	method: StorageProviderMethod,
	path: &'static str,
}

const NODE: Endpoint = Endpoint { method: StorageProviderMethod::Put, path: "node" };
const READ: Endpoint = Endpoint { method: StorageProviderMethod::Get, path: "read" };
const COMMIT: Endpoint = Endpoint { method: StorageProviderMethod::Post, path: "commit" };
const COMMITMENT: Endpoint = Endpoint { method: StorageProviderMethod::Get, path: "commitment" };
const MMR_PROOF: Endpoint = Endpoint { method: StorageProviderMethod::Get, path: "mmr_proof" };
const CHECKPOINT_SIGNATURE: Endpoint =
	Endpoint { method: StorageProviderMethod::Get, path: "checkpoint-signature" };
const INFO: Endpoint = Endpoint { method: StorageProviderMethod::Get, path: "info" };
const NEGOTIATE: Endpoint = Endpoint { method: StorageProviderMethod::Post, path: "negotiate" };

/// One provider's API, authenticated as the bucket owner.
pub struct ProviderClient {
	host: Arc<dyn RemoteStorageHost>,
	base_url: String,
	key: RemoteStorageKey,
}

impl ProviderClient {
	/// The provider at `base_url`, reached through `host` and authenticated
	/// with `key`.
	pub fn new(host: Arc<dyn RemoteStorageHost>, base_url: String, key: RemoteStorageKey) -> Self {
		Self { host, base_url, key }
	}

	/// The key requests are authenticated with.
	pub fn key(&self) -> &RemoteStorageKey {
		&self.key
	}

	/// Upload one chunk of at most [`CHUNK_SIZE`] bytes and return its leaf
	/// hash.
	pub async fn put_chunk(&self, bucket_id: u64, chunk: &[u8]) -> Result<H256, ProviderError> {
		let hash = hash_leaf(chunk);
		let body = UploadNode {
			bucket_id,
			hash: hex_h256(&hash),
			data: Some(BASE64.encode(chunk)),
			children: None,
		};
		self.send_json::<Ignored>(NODE, "", Some(bucket_id), &body).await?;
		Ok(hash)
	}

	/// Upload the internal nodes of the chunk tree over `chunk_hashes`, whose
	/// chunks are uploaded, and return the tree's root, the data root.
	pub async fn put_tree(
		&self,
		bucket_id: u64,
		chunk_hashes: &[H256],
	) -> Result<H256, ProviderError> {
		let (root, nodes) = merkle_tree(chunk_hashes);
		for MerkleNode { left, right } in nodes {
			let body = UploadNode {
				bucket_id,
				hash: hex_h256(&super::proofs::hash_children(left, right)),
				data: None,
				children: Some(vec![hex_h256(&left), hex_h256(&right)]),
			};
			self.send_json::<Ignored>(NODE, "", Some(bucket_id), &body).await?;
		}
		Ok(root)
	}

	/// Upload `blob` (not empty) and return its CID.
	pub async fn put_blob(&self, bucket_id: u64, blob: &[u8]) -> Result<H256, ProviderError> {
		let mut hashes = Vec::with_capacity(blob.len().div_ceil(CHUNK_SIZE));
		for chunk in blob.chunks(CHUNK_SIZE) {
			hashes.push(self.put_chunk(bucket_id, chunk).await?);
		}
		self.put_tree(bucket_id, &hashes).await
	}

	/// The chunks `chunks` of the data under `data_root`, which has
	/// `chunk_count` chunks, each verified against `data_root`. Every chunk but
	/// the last of the data has [`CHUNK_SIZE`] bytes.
	pub async fn read_chunks(
		&self,
		bucket_id: u64,
		data_root: &H256,
		chunk_count: u64,
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, ProviderError> {
		self.read_range(bucket_id, data_root, Some(chunk_count), chunks).await
	}

	/// The first `max_chunks` chunks of the data under `data_root`, joined,
	/// for data of unknown size. Each chunk verifies against `data_root` under
	/// the chunk count the provider reports, so the caller checks the CID of
	/// the result.
	pub async fn read_blob_prefix(
		&self,
		bucket_id: u64,
		data_root: &H256,
		max_chunks: u64,
	) -> Result<Vec<u8>, ProviderError> {
		Ok(self.read_range(bucket_id, data_root, None, 0..max_chunks).await?.concat())
	}

	/// Chunks `chunks` of `data_root`, in as many `/read` requests as the
	/// provider's response limits need. Without `chunk_count`, the first
	/// response's count is used.
	async fn read_range(
		&self,
		bucket_id: u64,
		data_root: &H256,
		chunk_count: Option<u64>,
		chunks: Range<u64>,
	) -> Result<Vec<Vec<u8>>, ProviderError> {
		let chunk_size = CHUNK_SIZE as u64;
		let mut chunk_count = chunk_count;
		let mut end = chunks.end;
		let mut next = chunks.start;
		let mut read = Vec::new();
		while next < end.min(chunk_count.unwrap_or(u64::MAX)) {
			let query = format!(
				"bucket_id={bucket_id}&data_root={}&offset={}&length={}",
				hex_h256(data_root),
				next * chunk_size,
				(end - next).saturating_mul(chunk_size),
			);
			let page: ReadResponse = self.send(READ, &query, Some(bucket_id), Vec::new()).await?;
			let count = *chunk_count.get_or_insert(page.chunk_count);
			end = end.min(count);
			if page.start_chunk != next || page.chunk_count != count || page.chunks.is_empty() {
				return Err(ProviderError::VerificationFailed);
			}
			for (index, chunk) in (next..).zip(page.chunks) {
				let data =
					BASE64.decode(&chunk.data).map_err(|error| invalid(READ, error.to_string()))?;
				let hash = hash_leaf(&data);
				let sized = index + 1 == count || data.len() == CHUNK_SIZE;
				if index >= end ||
					chunk.hash != hash ||
					!sized || !verify_merkle_proof(hash, index, count, &chunk.proof, data_root)
				{
					return Err(ProviderError::VerificationFailed);
				}
				read.push(data);
				next = index + 1;
			}
		}
		Ok(read)
	}

	/// Append `data_roots` to the bucket's MMR, in order, and return the
	/// commitment the provider signed over the result.
	pub async fn commit(
		&self,
		bucket_id: u64,
		data_roots: &[H256],
	) -> Result<SignedCommitment, ProviderError> {
		let body =
			CommitRequest { bucket_id, data_roots: data_roots.iter().map(hex_h256).collect() };
		let response: CommitmentResponse =
			self.send_json(COMMIT, "", Some(bucket_id), &body).await?;
		response.signed(COMMIT)
	}

	/// The bucket's current commitment, or `None` when the provider holds no
	/// data for it yet.
	pub async fn commitment(&self, bucket_id: u64) -> Result<Option<Commitment>, ProviderError> {
		let query = format!("bucket_id={bucket_id}");
		match self
			.send::<CommitmentResponse>(COMMITMENT, &query, Some(bucket_id), Vec::new())
			.await
		{
			Ok(response) => Ok(Some(response.commitment())),
			Err(ProviderError::Status { status: 404, .. }) => Ok(None),
			Err(error) => Err(error),
		}
	}

	/// Leaf `leaf_index`, counted from `start_seq`, of `commitment` and its
	/// proof. The caller verifies it.
	pub async fn mmr_proof(
		&self,
		bucket_id: u64,
		commitment: &Commitment,
		leaf_index: u64,
	) -> Result<MmrProof, ProviderError> {
		let query = format!(
			"bucket_id={bucket_id}&leaf_index={leaf_index}&mmr_root={}&start_seq={}&leaf_count={}",
			hex_h256(&commitment.mmr_root),
			commitment.start_seq,
			commitment.leaf_count,
		);
		self.send(MMR_PROOF, &query, Some(bucket_id), Vec::new()).await
	}

	/// The provider's signature over the bucket's current commitment, for the
	/// on-chain `checkpoint`.
	pub async fn checkpoint_signature(
		&self,
		bucket_id: u64,
	) -> Result<SignedCommitment, ProviderError> {
		let query = format!("bucket_id={bucket_id}");
		let response: CommitmentResponse =
			self.send(CHECKPOINT_SIGNATURE, &query, Some(bucket_id), Vec::new()).await?;
		response.signed(CHECKPOINT_SIGNATURE)
	}

	/// The provider's account, which signs its terms and commitments.
	pub async fn provider_account(&self) -> Result<[u8; 32], ProviderError> {
		let info: InfoResponse = self.send(INFO, "", None, Vec::new()).await?;
		let account: AccountId32 = info
			.provider_id
			.parse()
			.map_err(|_| invalid(INFO, "provider_id is not an account".to_string()))?;
		Ok(account.0)
	}

	/// Ask the provider to sign terms for a new bucket owned by this key.
	pub async fn negotiate(&self, request: &TermsRequest) -> Result<SignedTerms, ProviderError> {
		let body = NegotiateRequest {
			owner: AccountId32(self.key.account_id()).to_string(),
			max_bytes: request.max_bytes.to_string(),
			duration: request.duration,
			price_per_byte: request.price_per_byte.to_string(),
			nonce: request.nonce.to_string(),
			bucket: None,
		};
		let response: NegotiateResponse = self.send_json(NEGOTIATE, "", None, &body).await?;
		let terms = response.terms;
		Ok(SignedTerms {
			max_bytes: number(NEGOTIATE, &terms.max_bytes)?,
			duration: terms.duration,
			price_per_byte: number(NEGOTIATE, &terms.price_per_byte)?,
			valid_until: terms.valid_until,
			nonce: number(NEGOTIATE, &terms.nonce)?,
			signature: multi_signature(NEGOTIATE, &response.signature)?,
		})
	}

	async fn send_json<T: DeserializeOwned>(
		&self,
		endpoint: Endpoint,
		query: &str,
		bucket_id: Option<u64>,
		body: &impl Serialize,
	) -> Result<T, ProviderError> {
		let body = serde_json::to_vec(body).expect("provider request bodies serialize");
		self.send(endpoint, query, bucket_id, body).await
	}

	/// Send `body` to `endpoint` with the query string `query`, signed as the
	/// bucket owner when it names `bucket_id`, and decode the JSON answer.
	async fn send<T: DeserializeOwned>(
		&self,
		endpoint: Endpoint,
		query: &str,
		bucket_id: Option<u64>,
		body: Vec<u8>,
	) -> Result<T, ProviderError> {
		let Endpoint { method, path } = endpoint;
		let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
		if let Some(bucket_id) = bucket_id {
			headers.push(("Authorization".to_string(), self.auth_header(method, bucket_id)));
		}
		let separator = if query.is_empty() { "" } else { "?" };
		let url = format!("{}/{path}{separator}{query}", self.base_url);
		let response = self
			.host
			.request(StorageProviderRequest { method, url, headers, body })
			.await
			.map_err(|error| ProviderError::Unreachable { reason: error.reason })?;
		if !(200..300).contains(&response.status) {
			return Err(ProviderError::Status {
				request: endpoint,
				status: response.status,
				body: String::from_utf8_lossy(&response.body).into_owned(),
			});
		}
		serde_json::from_slice(&response.body).map_err(|error| invalid(endpoint, error.to_string()))
	}

	/// `Web3Storage <public key>:<signature>:<timestamp>`, the signature over
	/// `web3storage:<method>:<bucket id>:<timestamp>`.
	fn auth_header(&self, method: StorageProviderMethod, bucket_id: u64) -> String {
		let timestamp = current_unix_secs();
		let message = format!("web3storage:{method}:{bucket_id}:{timestamp}");
		let signature = self.key.sign(message.as_bytes());
		format!(
			"Web3Storage 0x{}:0x{}:{timestamp}",
			hex::encode(self.key.account_id()),
			hex::encode(signature)
		)
	}
}

fn invalid(request: Endpoint, reason: String) -> ProviderError {
	ProviderError::InvalidResponse { request, reason }
}

fn hex_h256(hash: &H256) -> String {
	format!("0x{}", hex::encode(hash.as_bytes()))
}

/// A SCALE-encoded `MultiSignature` written as hex, with or without `0x`.
fn multi_signature(request: Endpoint, encoded: &str) -> Result<MultiSignature, ProviderError> {
	let bytes = hex::decode(encoded.trim_start_matches("0x"))
		.map_err(|error| invalid(request, error.to_string()))?;
	MultiSignature::decode(&mut bytes.as_slice())
		.map_err(|error| invalid(request, error.to_string()))
}

/// A number the provider writes as a JSON number or a decimal string.
fn number<T: core::str::FromStr>(
	request: Endpoint,
	value: &serde_json::Value,
) -> Result<T, ProviderError> {
	let text = match value {
		serde_json::Value::String(text) => text.clone(),
		serde_json::Value::Number(number) => number.to_string(),
		other => return Err(invalid(request, format!("expected a number, got {other}"))),
	};
	text.parse()
		.map_err(|_| invalid(request, format!("{text} is not a number in range")))
}

#[derive(Serialize)]
struct UploadNode {
	bucket_id: u64,
	hash: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	data: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	children: Option<Vec<String>>,
}

/// A JSON answer whose content the client does not need.
#[derive(Deserialize)]
struct Ignored {}

#[derive(Serialize)]
struct CommitRequest {
	bucket_id: u64,
	data_roots: Vec<String>,
}

/// The answer of `/commit`, `/commitment` and `/checkpoint-signature`.
#[derive(Deserialize)]
struct CommitmentResponse {
	mmr_root: H256,
	start_seq: u64,
	leaf_count: u64,
	provider_signature: String,
}

impl CommitmentResponse {
	fn commitment(&self) -> Commitment {
		Commitment {
			mmr_root: self.mmr_root,
			start_seq: self.start_seq,
			leaf_count: self.leaf_count,
		}
	}

	fn signed(self, request: Endpoint) -> Result<SignedCommitment, ProviderError> {
		Ok(SignedCommitment {
			commitment: self.commitment(),
			signature: multi_signature(request, &self.provider_signature)?,
		})
	}
}

#[derive(Deserialize)]
struct ReadResponse {
	start_chunk: u64,
	chunk_count: u64,
	chunks: Vec<ReadChunk>,
}

#[derive(Deserialize)]
struct ReadChunk {
	hash: H256,
	data: String,
	proof: Vec<H256>,
}

#[derive(Deserialize)]
struct InfoResponse {
	provider_id: String,
}

#[derive(Serialize)]
struct NegotiateRequest {
	owner: String,
	max_bytes: String,
	duration: u32,
	price_per_byte: String,
	nonce: String,
	bucket: Option<u64>,
}

#[derive(Deserialize)]
struct NegotiateResponse {
	terms: NegotiatedTerms,
	signature: String,
}

#[derive(Deserialize)]
struct NegotiatedTerms {
	max_bytes: serde_json::Value,
	duration: u32,
	price_per_byte: serde_json::Value,
	valid_until: u32,
	nonce: serde_json::Value,
}
