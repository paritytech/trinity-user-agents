//! The DUB's attester endpoint, which the refresh asks before it checks the
//! attester's allowance on People.

use serde::Deserialize;
use url::Url;

/// The attester endpoint's path under the DUB's base URL.
const ATTESTER_PATH: &str = "api/v1/attester";

/// The largest answer from the attester endpoint the core reads.
pub const MAX_ATTESTER_BYTES: u32 = 4 * 1024;

/// The attester endpoint of the DUB whose base URL is `dub`, resolved as a
/// relative reference against it, or `None` when `dub` is not a URL.
pub fn attester_url(dub: &str) -> Option<String> {
	let endpoint = Url::parse(dub).ok()?.join(ATTESTER_PATH).ok()?;
	Some(endpoint.into())
}

/// The account `body` names, the endpoint's JSON answer
/// `{"attester": "0x…"}`, or `None` when it names no 32-byte account in hex.
pub fn attester_in(body: &[u8]) -> Option<[u8; 32]> {
	#[derive(Deserialize)]
	struct Answer {
		attester: String,
	}

	let Answer { attester } = serde_json::from_slice(body).ok()?;
	let digits = attester.strip_prefix("0x").unwrap_or(&attester);
	hex::decode(digits).ok()?.try_into().ok()
}

#[cfg(test)]
mod tests;
