//! The host's HTTP fetches for the stack's descriptor and its DUB's attester.

use core::time::Duration;

use truapi::latest::GenericError;

use super::{StackFetchAnswer, StackFetchRequest, StackFetchResponse};
use crate::time::{self, Timer};

/// How long the host has to answer a fetch before it counts as unreachable.
pub const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

/// Sends the core's HTTP requests with the host's HTTP client.
#[async_trait::async_trait]
pub trait StackFetcher: Send + Sync {
	/// Sends the `GET` [`StackFetchRequest`] describes, for the stack's
	/// descriptor or its DUB's attester, and returns what the server answered.
	/// Fails when no answer could be read.
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchAnswer, GenericError>;
}

/// Asks `fetcher` for what `request` names, within [`FETCH_TIMEOUT`]. Fails
/// with the host's reason, or why its answer serves nothing.
pub async fn ask(
	fetcher: &dyn StackFetcher,
	request: StackFetchRequest,
	timer: &dyn Timer,
) -> Result<StackFetchResponse, String> {
	let fetch = fetcher.fetch_stack_descriptor(request.clone());
	let response = match time::within_on(timer, FETCH_TIMEOUT, fetch).await {
		Some(answer) => answer
			.map_err(|error| error.reason)
			.and_then(|answer| answer.into_response(&request).map_err(|error| error.to_string())),
		None => Err(format!("no answer within {}s", FETCH_TIMEOUT.as_secs())),
	};
	if let Err(reason) = &response {
		tracing::debug!("fetch of {} failed: {reason}", request.url);
	}
	response
}
