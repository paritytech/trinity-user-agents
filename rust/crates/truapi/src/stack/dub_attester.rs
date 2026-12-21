//! The reads behind the DUB check: the attester the DUB names, the attestations
//! People holds for it, and People's genesis hash. The refresh runs the check
//! while the core runs, and `claim_check` before a username claim.

use core::time::Duration;

use serde::Deserialize;
use truapi::latest::GenericError;
use url::Url;

use super::{
	StackFetchRequest, StackFetchResponse,
	fetcher::{self, StackFetcher},
};
use crate::{
	key_hash,
	time::{self, Timer},
};

/// The attester endpoint's path under the DUB's base URL.
const ATTESTER_PATH: &str = "api/v1/attester";

/// The largest answer from the attester endpoint the core reads.
const MAX_ATTESTER_BYTES: u32 = 4 * 1024;

/// How long People has to answer a read before it counts as unreachable.
pub const PEOPLE_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Why the DUB's attester, or People's answer about it, could not be read.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum DubReadError {
	/// The DUB's base URL does not parse.
	#[cfg(not(target_arch = "wasm32"))]
	#[error("{dub} is not a URL")]
	NotAUrl {
		/// The DUB's base URL as the stack names it.
		dub: String,
	},
	/// The fetch from the DUB failed: the host's reason, the time limit or the
	/// size limit.
	#[error("{reason}")]
	Fetch {
		/// Why the fetch failed.
		reason: String,
	},
	/// The DUB's answer names no 32-byte attester.
	#[error("the DUB's answer names no 32-byte attester")]
	NoAttester,
	/// The host could not read People.
	#[error("{reason}")]
	People {
		/// The host's reason.
		reason: String,
	},
	/// People gave no answer within [`PEOPLE_READ_TIMEOUT`].
	#[error("People gave no answer within {}s", PEOPLE_READ_TIMEOUT.as_secs())]
	PeopleSilent,
	/// People's `PeopleLite.AttestationAllowance` entry is not a `u32`.
	#[error("PeopleLite.AttestationAllowance is not a u32")]
	AllowanceNotU32,
	/// People holds no hash for block 0.
	#[cfg(not(target_arch = "wasm32"))]
	#[error("People holds no hash for block 0")]
	NoGenesis,
	/// People's hash for block 0 is not 32 bytes long.
	#[cfg(not(target_arch = "wasm32"))]
	#[error("People's hash for block 0 is {length} bytes long")]
	GenesisLength {
		/// The hash's length in bytes.
		length: usize,
	},
	/// The claim check ran out of time before this step answered.
	#[cfg(not(target_arch = "wasm32"))]
	#[error("no answer within {secs}s")]
	OutOfTime {
		/// The time the step had, in seconds.
		secs: u64,
	},
}

/// Reads the People chain's storage for the DUB check.
#[async_trait::async_trait]
pub trait PeopleStorage: Send + Sync {
	/// The value People stores under `key`, if any. Fails when People can't be
	/// read.
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError>;
}

/// The DUB's attester endpoint, `api/v1/attester` resolved against the base URL
/// `dub`. `None` when `dub` isn't a URL.
pub fn attester_url(dub: &str) -> Option<String> {
	let endpoint = Url::parse(dub).ok()?.join(ATTESTER_PATH).ok()?;
	Some(endpoint.into())
}

/// Asks the attester endpoint at `url` for the DUB's attester. Fails with the
/// reason it gave none.
pub async fn ask_attester(
	url: &str,
	fetcher: &dyn StackFetcher,
	timer: &dyn Timer,
) -> Result<[u8; 32], DubReadError> {
	let request = StackFetchRequest {
		url: url.to_owned(),
		if_none_match: None,
		max_bytes: MAX_ATTESTER_BYTES,
	};
	let response = fetcher::ask(fetcher, request, timer).await;
	let StackFetchResponse::Document { bytes, .. } =
		response.map_err(|reason| DubReadError::Fetch { reason })?
	else {
		return Err(DubReadError::NoAttester);
	};
	attester_in(&bytes).ok_or(DubReadError::NoAttester)
}

/// The attestations `attester` has left in `PeopleLite.AttestationAllowance`,
/// `0` when People holds no entry. Fails when People gives no answer within
/// [`PEOPLE_READ_TIMEOUT`] or the entry isn't a `u32`.
pub async fn read_attestations(
	attester: [u8; 32],
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<u32, DubReadError> {
	use parity_scale_codec::DecodeAll;

	let stored = read_people(people, attestation_allowance_key(&attester), timer).await?;
	let Some(bytes) = stored else { return Ok(0) };
	u32::decode_all(&mut bytes.as_slice()).map_err(|_| DubReadError::AllowanceNotU32)
}

/// The genesis hash of the chain `people` reads, from its `System.BlockHash`
/// entry for block 0, which a chain keeps for good. Fails when it can't be read
/// within [`PEOPLE_READ_TIMEOUT`].
#[cfg(not(target_arch = "wasm32"))]
pub async fn read_genesis(
	people: &impl PeopleStorage,
	timer: &impl Timer,
) -> Result<[u8; 32], DubReadError> {
	let stored = read_people(people, block_zero_hash_key(), timer).await?;
	let stored = stored.ok_or(DubReadError::NoGenesis)?;
	stored
		.try_into()
		.map_err(|stored: Vec<u8>| DubReadError::GenesisLength { length: stored.len() })
}

/// What People stores under `key`, read within [`PEOPLE_READ_TIMEOUT`].
async fn read_people(
	people: &dyn PeopleStorage,
	key: Vec<u8>,
	timer: &dyn Timer,
) -> Result<Option<Vec<u8>>, DubReadError> {
	match time::within_on(timer, PEOPLE_READ_TIMEOUT, people.storage(key)).await {
		Some(stored) => stored.map_err(|error| DubReadError::People { reason: error.reason }),
		None => Err(DubReadError::PeopleSilent),
	}
}

/// The account in the endpoint's JSON answer `{"attester": "0x…"}`, or `None`
/// when it holds no 32-byte account in hex.
fn attester_in(body: &[u8]) -> Option<[u8; 32]> {
	#[derive(Deserialize)]
	struct Answer {
		attester: String,
	}

	let Answer { attester } = serde_json::from_slice(body).ok()?;
	let digits = attester.strip_prefix("0x").unwrap_or(&attester);
	hex::decode(digits).ok()?.try_into().ok()
}

/// The key of block 0's entry in `System.BlockHash`, a map hashed with
/// `Twox64Concat` over `u32` block numbers.
#[cfg(not(target_arch = "wasm32"))]
fn block_zero_hash_key() -> Vec<u8> {
	[
		sp_crypto_hashing::twox_128(b"System").as_slice(),
		&sp_crypto_hashing::twox_128(b"BlockHash"),
		&key_hash::twox_64_concat(&0u32.to_le_bytes()),
	]
	.concat()
}

/// The key of `attester`'s entry in `PeopleLite.AttestationAllowance`, a map
/// hashed with `Blake2_128Concat`.
fn attestation_allowance_key(attester: &[u8; 32]) -> Vec<u8> {
	[
		sp_crypto_hashing::twox_128(b"PeopleLite").as_slice(),
		&sp_crypto_hashing::twox_128(b"AttestationAllowance"),
		&key_hash::blake2_128_concat(attester),
	]
	.concat()
}

#[cfg(test)]
mod tests;
