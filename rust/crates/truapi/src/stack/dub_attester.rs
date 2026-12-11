//! The check of the stack's DUB: the attester its endpoint names, and the
//! attestations People holds for that attester. The refresh runs it while
//! the core runs, and a host runs it before a username claim through
//! `check_dub_for_claim`.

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

/// How long People has to answer a read of an attester's attestations before
/// it counts as unreachable.
pub const PEOPLE_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Reads storage on the stack's People chain, for the check of the DUB.
#[async_trait::async_trait]
pub trait PeopleStorage: Send + Sync {
	/// The value People stores under `key`, `None` when it stores none.
	/// Fails when People cannot be read.
	async fn storage(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, GenericError>;
}

/// Why the check of the stack's DUB stops a username claim.
#[must_use]
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
pub enum DubCheckError {
	/// People holds no attestations for the attester the DUB named, as after
	/// People is wiped and before the DUB is attested again. People refuses
	/// the usernames such a DUB attests, so the claim would fail.
	#[error("People holds no attestations for the DUB's attester 0x{}", hex::encode(attester))]
	OutOfService {
		/// The account the DUB gave as its attester.
		attester: [u8; 32],
	},
	/// The DUB could not be asked, or its answer named no attester, so there
	/// is no attester to claim with.
	#[error("the DUB's attester could not be read: {reason}")]
	Unreachable {
		/// Why the attester could not be read.
		reason: String,
	},
}

/// Checks the DUB whose base URL is `dub` before a username claim, and
/// returns the attester the claim names.
///
/// Asks the DUB for its attester through `fetcher`, then People, through
/// `people`, for the attester's attestations. When People cannot be read,
/// the claim goes ahead with the attester and People decides. Fails with
/// [`DubCheckError::OutOfService`] when People holds no attestations for the
/// attester, and with [`DubCheckError::Unreachable`] when the DUB cannot be
/// asked or names no attester.
#[cfg(not(target_arch = "wasm32"))]
pub async fn check_dub_for_claim(
	dub: &str,
	fetcher: &dyn StackFetcher,
	people: &dyn PeopleStorage,
	timer: &dyn Timer,
) -> Result<[u8; 32], DubCheckError> {
	let url = attester_url(dub)
		.ok_or_else(|| DubCheckError::Unreachable { reason: format!("{dub} is not a URL") })?;
	let attester = ask_attester(&url, fetcher, timer)
		.await
		.map_err(|reason| DubCheckError::Unreachable { reason })?;
	match read_attestations(attester, people, timer).await {
		Ok(0) => Err(DubCheckError::OutOfService { attester }),
		Ok(_) => Ok(attester),
		Err(reason) => {
			tracing::debug!("the claim goes ahead without People's answer: {reason}");
			Ok(attester)
		},
	}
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

	let read = people.storage(attestation_allowance_key(&attester));
	let stored = match select(read, timer.sleep(PEOPLE_READ_TIMEOUT)).await {
		Either::Left((stored, _)) => stored.map_err(|error| error.reason)?,
		Either::Right(_) => {
			return Err(format!("People gave no answer within {}s", PEOPLE_READ_TIMEOUT.as_secs()));
		},
	};
	let Some(bytes) = stored else { return Ok(0) };
	u32::decode_all(&mut bytes.as_slice())
		.map_err(|error| format!("PeopleLite.AttestationAllowance is not a u32: {error}"))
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
