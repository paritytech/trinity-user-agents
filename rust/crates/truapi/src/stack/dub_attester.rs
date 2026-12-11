//! The reads behind the check of the stack's DUB: the attester its endpoint
//! names, and the attestations People holds for that attester. The refresh
//! runs the check while the core runs. `claim_check` runs it before a
//! username claim, and also reads the genesis hash of the chain the host
//! reads as People.

use core::time::Duration;

use futures::future::{Either, select};
use serde::Deserialize;
use truapi::latest::GenericError;
use url::Url;

use super::{
	StackFetchRequest, StackFetchResponse,
	fetcher::{self, StackFetcher},
};
use crate::{runtime::statement_allowance, time::Timer};

/// The attester endpoint's path under the DUB's base URL.
const ATTESTER_PATH: &str = "api/v1/attester";

/// The largest answer from the attester endpoint the core reads.
const MAX_ATTESTER_BYTES: u32 = 4 * 1024;

/// How long People has to answer a read before it counts as unreachable.
pub const PEOPLE_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Reads storage on the stack's People chain, for the check of the DUB.
#[async_trait::async_trait]
pub trait PeopleStorage: Send + Sync {
	/// The value People stores under `key`, `None` when it stores none.
	/// Fails when People cannot be read.
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError>;
}

/// The attester endpoint of the DUB whose base URL is `dub`, resolved as a
/// relative reference against it, or `None` when `dub` is not a URL.
pub fn attester_url(dub: &str) -> Option<String> {
	let endpoint = Url::parse(dub).ok()?.join(ATTESTER_PATH).ok()?;
	Some(endpoint.into())
}

/// The attester the DUB's endpoint at `url` names, asked through `fetcher`.
/// Fails with why it named none.
pub async fn ask_attester(
	url: &str,
	fetcher: &dyn StackFetcher,
	timer: &dyn Timer,
) -> Result<[u8; 32], String> {
	let request = StackFetchRequest {
		url: url.to_owned(),
		if_none_match: None,
		max_bytes: MAX_ATTESTER_BYTES,
	};
	let StackFetchResponse::Document { bytes, .. } = fetcher::ask(fetcher, request, timer).await?
	else {
		return Err("the DUB answered 304 Not Modified to a plain GET".to_owned());
	};
	attester_in(&bytes).ok_or_else(|| "the DUB's answer names no 32-byte attester".to_owned())
}

/// The attestations `attester` has left in People's
/// `PeopleLite.AttestationAllowance`, read through `people`: `0` when People
/// holds no entry for it. Fails with why People could not be read within
/// [`PEOPLE_READ_TIMEOUT`], or why its entry is not a count.
pub async fn read_attestations(
	attester: [u8; 32],
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<u32, String> {
	use parity_scale_codec::DecodeAll;

	let stored = read_people(people, attestation_allowance_key(&attester), timer).await?;
	let Some(bytes) = stored else { return Ok(0) };
	u32::decode_all(&mut bytes.as_slice())
		.map_err(|error| format!("PeopleLite.AttestationAllowance is not a u32: {error}"))
}

/// The genesis hash of the chain `people` reads: its `System.BlockHash`
/// entry for block 0, which a chain keeps for good. Fails with why it could
/// not be read within [`PEOPLE_READ_TIMEOUT`].
#[cfg(not(target_arch = "wasm32"))]
pub async fn read_genesis(
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<[u8; 32], String> {
	let stored = read_people(people, block_zero_hash_key(), timer).await?;
	let stored = stored.ok_or("People holds no hash for block 0")?;
	stored.try_into().map_err(|stored: Vec<u8>| {
		format!("People's hash for block 0 is {} bytes long", stored.len())
	})
}

/// What People stores under `key`, read through `people` within
/// [`PEOPLE_READ_TIMEOUT`]. Fails with why People gave no answer.
async fn read_people(
	people: &dyn PeopleStorage,
	key: Vec<u8>,
	timer: &dyn Timer,
) -> Result<Option<Vec<u8>>, String> {
	match select(people.storage(key), timer.sleep(PEOPLE_READ_TIMEOUT)).await {
		Either::Left((stored, _)) => stored.map_err(|error| error.reason),
		Either::Right(_) => {
			Err(format!("People gave no answer within {}s", PEOPLE_READ_TIMEOUT.as_secs()))
		},
	}
}

/// The account `body` names, the endpoint's JSON answer
/// `{"attester": "0x…"}`, or `None` when it names no 32-byte account in hex.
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
		&statement_allowance::twox_64_concat(&0u32.to_le_bytes()),
	]
	.concat()
}

/// The key of `attester`'s entry in `PeopleLite.AttestationAllowance`, a map
/// hashed with `Blake2_128Concat`.
fn attestation_allowance_key(attester: &[u8; 32]) -> Vec<u8> {
	[
		sp_crypto_hashing::twox_128(b"PeopleLite").as_slice(),
		&sp_crypto_hashing::twox_128(b"AttestationAllowance"),
		&statement_allowance::blake2_128_concat(attester),
	]
	.concat()
}

#[cfg(test)]
mod tests;
