//! The requests a worker's script makes with `fetch`.
//!
//! The core decides whether the product may reach each address, as it does for a
//! request from a web view, and follows redirects itself so that every address on the
//! way is asked about. The host makes each single request through [`WorkerHttpClient`].

use truapi_worker::{HttpRequest, HttpResponse};
use url::Url;

/// Most bytes a request's body or a response's body may have. The script's heap, which
/// both pass through, is twice this.
const MAX_BODY_BYTES: usize = 16 << 20;

/// Most redirects one request follows, the number browsers stop at.
const MAX_REDIRECTS: usize = 20;

/// One header of a request or a response.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WorkerHttpHeader {
	/// The header's name, in any case.
	pub name: String,
	/// The header's value.
	pub value: String,
}

/// One request for the host to make.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WorkerHttpRequest {
	/// The method, such as `GET`.
	pub method: String,
	/// The absolute `http` or `https` address.
	pub url: String,
	/// The headers to send.
	pub headers: Vec<WorkerHttpHeader>,
	/// The body, empty when the request has none.
	pub body: Vec<u8>,
	/// Most bytes of a response body the core accepts. A host may stop reading a larger
	/// one and fail the request.
	pub max_response_bytes: u64,
}

/// The answer to a [`WorkerHttpRequest`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WorkerHttpResponse {
	/// The status code.
	pub status: u16,
	/// The headers received.
	pub headers: Vec<WorkerHttpHeader>,
	/// The whole body.
	pub body: Vec<u8>,
}

/// Why a host could not make a request.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum WorkerHttpError {
	/// No response arrived.
	#[error("{reason}")]
	Failed {
		/// What went wrong, for the product's developer to read.
		reason: String,
	},
}

/// Makes the requests of worker scripts, one at a time and as given.
///
/// An implementation sends no cookies and no stored credentials, keeps no cache, and
/// does not follow a redirect: it returns the redirecting response, and the core decides
/// whether the product may reach the next address.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait WorkerHttpClient: Send + Sync {
	/// Make `request` and return the response whatever its status.
	async fn send(&self, request: WorkerHttpRequest) -> Result<WorkerHttpResponse, WorkerHttpError>;
}

/// Why a script's request got no response.
#[derive(Debug, derive_more::Display, PartialEq, Eq)]
pub(super) enum RequestError {
	#[display("{_0} is not an http or https address")]
	NotAnAddress(String),
	#[display("network access to {_0} is not allowed")]
	Denied(String),
	#[display("the request body is larger than {MAX_BODY_BYTES} bytes")]
	RequestTooLarge,
	#[display("the response body is larger than {MAX_BODY_BYTES} bytes")]
	ResponseTooLarge,
	#[display("the request was redirected more than {MAX_REDIRECTS} times")]
	TooManyRedirects,
	#[display("{_0}")]
	Failed(String),
}

/// Make `request` for a product that `allowed` answers for, following its redirects.
///
/// `allowed` says whether the product may reach a host. It is asked about the address
/// of the request and about every address a redirect leads to.
pub(super) async fn fetch<A>(
	allowed: impl Fn(String) -> A,
	client: &dyn WorkerHttpClient,
	request: HttpRequest,
) -> Result<HttpResponse, RequestError>
where
	A: Future<Output = bool>,
{
	if request.body.len() > MAX_BODY_BYTES {
		return Err(RequestError::RequestTooLarge);
	}
	let HttpRequest { mut method, url, mut headers, mut body } = request;
	let mut address = Url::parse(&url).map_err(|_| RequestError::NotAnAddress(url))?;

	for _ in 0..=MAX_REDIRECTS {
		let host = remote_host(&address)?;
		if !allowed(host.clone()).await {
			return Err(RequestError::Denied(host));
		}
		let response = client
			.send(WorkerHttpRequest {
				method: method.clone(),
				url: address.to_string(),
				headers: headers
					.iter()
					.map(|(name, value)| WorkerHttpHeader { name: name.clone(), value: value.clone() })
					.collect(),
				body: body.clone(),
				max_response_bytes: MAX_BODY_BYTES as u64,
			})
			.await
			.map_err(|WorkerHttpError::Failed { reason }| RequestError::Failed(reason))?;
		if response.body.len() > MAX_BODY_BYTES {
			return Err(RequestError::ResponseTooLarge);
		}

		let Some(next) = redirect_target(&address, &response) else {
			return Ok(HttpResponse {
				status: response.status,
				status_text: String::new(),
				headers: response.headers.into_iter().map(|header| (header.name, header.value)).collect(),
				body: response.body,
				url: address.to_string(),
			});
		};
		if becomes_get(response.status, &method) {
			method = "GET".to_string();
			body = Vec::new();
			headers.retain(|(name, _)| !name.to_ascii_lowercase().starts_with("content-"));
		}
		if next.origin() != address.origin() {
			headers.retain(|(name, _)| !name.eq_ignore_ascii_case("authorization"));
		}
		address = next;
	}
	Err(RequestError::TooManyRedirects)
}

/// The host of `address` as the permission for it names it.
fn remote_host(address: &Url) -> Result<String, RequestError> {
	let host = address.host_str().filter(|_| matches!(address.scheme(), "http" | "https"));
	host.map(str::to_string).ok_or_else(|| RequestError::NotAnAddress(address.to_string()))
}

/// Where `response` redirects the request made to `address`, if it does.
fn redirect_target(address: &Url, response: &WorkerHttpResponse) -> Option<Url> {
	if !matches!(response.status, 301 | 302 | 303 | 307 | 308) {
		return None;
	}
	let location =
		response.headers.iter().find(|header| header.name.eq_ignore_ascii_case("location"))?;
	address.join(&location.value).ok()
}

/// Whether a redirect with `status` turns a request with `method` into a `GET` without
/// a body, as the Fetch standard says.
fn becomes_get(status: u16, method: &str) -> bool {
	match status {
		303 => !matches!(method, "GET" | "HEAD"),
		301 | 302 => method == "POST",
		_ => false,
	}
}

#[cfg(test)]
mod tests;
