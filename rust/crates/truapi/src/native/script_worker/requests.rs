//! The requests a worker's script makes with `fetch`.
//!
//! The core decides whether the product may reach each address, as it does for a
//! request from a web view, and follows redirects itself so that every address on the
//! way is asked about. The host makes each single request through [`WorkerHttpClient`].

use truapi_worker::{HttpRequest, HttpResponse};
use url::Url;

/// Most redirects one request follows, the number browsers stop at.
const MAX_REDIRECTS: usize = 20;

/// Headers a script may not set, because they describe the connection or name another
/// origin than the address the product was allowed to reach. A name that starts with
/// `proxy-` or `sec-` is refused as well. This is the list of the Fetch standard.
const FORBIDDEN_HEADERS: [&str; 21] = [
	"accept-charset",
	"accept-encoding",
	"access-control-request-headers",
	"access-control-request-method",
	"connection",
	"content-length",
	"cookie",
	"cookie2",
	"date",
	"dnt",
	"expect",
	"host",
	"keep-alive",
	"origin",
	"referer",
	"set-cookie",
	"te",
	"trailer",
	"transfer-encoding",
	"upgrade",
	"via",
];

/// One header of a request or a response.
#[derive(Debug, uniffi::Record)]
pub struct WorkerHttpHeader {
	/// The header's name, in any case.
	pub name: String,
	/// The header's value.
	pub value: String,
}

/// One request for the host to make.
#[derive(Debug, uniffi::Record)]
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
#[derive(Debug, uniffi::Record)]
pub struct WorkerHttpResponse {
	/// The status code.
	pub status: u16,
	/// The headers received.
	pub headers: Vec<WorkerHttpHeader>,
	/// The whole body.
	pub body: Vec<u8>,
}

/// Why a host could not make a request.
#[must_use]
#[derive(Debug, thiserror::Error, uniffi::Error)]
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
/// whether the product may reach the next address. It gives every request an outcome in
/// the end, by a timeout if need be, because a worker may have only so many unanswered.
#[uniffi::export(foreign)]
#[async_trait::async_trait]
pub trait WorkerHttpClient: Send + Sync {
	/// Make `request` and return the response whatever its status.
	async fn send(&self, request: WorkerHttpRequest) -> Result<WorkerHttpResponse, WorkerHttpError>;
}

/// Why a script's request got no response.
#[must_use]
#[derive(Debug, derive_more::Display, PartialEq, Eq)]
pub enum RequestError {
	#[display("{_0} is not an http or https address")]
	NotAnAddress(String),
	#[display("{_0} is not a method a worker may use")]
	Method(String),
	#[display("the header {_0} cannot be sent")]
	Header(String),
	#[display("network access to {_0} is not allowed")]
	Denied(String),
	#[display("the product's permission could not be read: {_0}")]
	PermissionUnread(String),
	#[display("the request body is larger than {_0} bytes")]
	RequestTooLarge(usize),
	#[display("the response body is larger than {_0} bytes")]
	ResponseTooLarge(usize),
	#[display("the request was redirected more than {MAX_REDIRECTS} times")]
	TooManyRedirects,
	#[display("{_0}")]
	Failed(String),
}

/// Make `request` for a product that `allowed` answers for, following its redirects.
///
/// `allowed` says whether the product may reach a host. It is asked about the address
/// of the request and about every address a redirect leads to. Neither body may be
/// larger than `max_body_bytes`.
///
/// The request comes from a script, and through an engine that may be at fault, so
/// nothing about it is taken as checked.
pub async fn fetch<A>(
	allowed: impl Fn(String) -> A,
	client: &dyn WorkerHttpClient,
	request: HttpRequest,
	max_body_bytes: usize,
) -> Result<HttpResponse, RequestError>
where
	A: Future<Output = Result<bool, RequestError>>,
{
	let HttpRequest { mut method, url, headers, mut body } = request;
	if body.len() > max_body_bytes {
		return Err(RequestError::RequestTooLarge(max_body_bytes));
	}
	if !is_token(&method) || ["CONNECT", "TRACE", "TRACK"].contains(&method.to_ascii_uppercase().as_str()) {
		return Err(RequestError::Method(method));
	}
	let mut headers = sendable_headers(headers)?;
	let mut address = Url::parse(&url).map_err(|_| RequestError::NotAnAddress(url))?;
	let max_response_bytes = u64::try_from(max_body_bytes).unwrap_or(u64::MAX);

	for _ in 0..=MAX_REDIRECTS {
		let host = remote_host(&address)?;
		if !allowed(host.clone()).await? {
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
				max_response_bytes,
			})
			.await
			.map_err(|WorkerHttpError::Failed { reason }| RequestError::Failed(reason))?;
		if response.body.len() > max_body_bytes {
			return Err(RequestError::ResponseTooLarge(max_body_bytes));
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

/// Whether `text` is a token of HTTP, which a method and a header name are.
fn is_token(text: &str) -> bool {
	!text.is_empty() &&
		text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
}

/// `headers` without those a script may not set. A header that is not one, or whose
/// value could start a second header, fails the request.
fn sendable_headers(headers: Vec<(String, String)>) -> Result<Vec<(String, String)>, RequestError> {
	let mut sendable = Vec::with_capacity(headers.len());
	for (name, value) in headers {
		if !is_token(&name) || value.bytes().any(|byte| matches!(byte, 0 | b'\r' | b'\n')) {
			return Err(RequestError::Header(name));
		}
		let lower = name.to_ascii_lowercase();
		let forbidden = FORBIDDEN_HEADERS.contains(&lower.as_str()) ||
			lower.starts_with("proxy-") ||
			lower.starts_with("sec-");
		if !forbidden {
			sendable.push((name, value));
		}
	}
	Ok(sendable)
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
