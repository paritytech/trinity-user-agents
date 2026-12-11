//! The host's HTTP fetches for the stack: its descriptor, and the attester of
//! its DUB.

use core::time::Duration;

use futures::future::{Either, select};
use truapi::latest::GenericError;

use super::{StackFetchRequest, StackFetchResponse};
use crate::time::Timer;

/// How long the host has to answer a fetch before it counts as unreachable.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Fetches over HTTP what the core asks for, with the host's HTTP client.
#[async_trait::async_trait]
pub trait StackFetcher: Send + Sync {
	/// Fetches the stack's descriptor, or the attester of the stack's DUB,
	/// over HTTP, as [`StackFetchRequest`] describes. Fails when the server
	/// gave no usable answer.
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchResponse, GenericError>;
}

/// Asks `fetcher` for what `request` names, within [`FETCH_TIMEOUT`]. Fails
/// with the host's reason, or with the limit the answer went over.
pub async fn ask(
	fetcher: &dyn StackFetcher,
	request: StackFetchRequest,
	timer: &dyn Timer,
) -> Result<StackFetchResponse, String> {
	let (url, max_bytes) = (request.url.clone(), request.max_bytes);
	let answer = select(fetcher.fetch_stack_descriptor(request), timer.sleep(FETCH_TIMEOUT));
	let response = match answer.await {
		Either::Left((response, _)) => response.map_err(|error| error.reason),
		Either::Right(_) => Err(format!("no answer within {}s", FETCH_TIMEOUT.as_secs())),
	};
	let response = response.and_then(|response| match &response {
		StackFetchResponse::Document { bytes, .. }
			if u32::try_from(bytes.len()).map_or(true, |length| length > max_bytes) =>
		{
			Err(format!("{} bytes is larger than {max_bytes}", bytes.len()))
		},
		_ => Ok(response),
	});
	if let Err(reason) = &response {
		tracing::debug!("fetch of {url} failed: {reason}");
	}
	response
}
