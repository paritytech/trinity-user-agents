use std::{collections::VecDeque, sync::Mutex};

use super::*;

/// A host that answers each request with the next of the responses it was given.
struct Scripted {
	answers: Mutex<VecDeque<Result<WorkerHttpResponse, WorkerHttpError>>>,
	sent: Mutex<Vec<WorkerHttpRequest>>,
}

impl Scripted {
	fn answering(answers: impl IntoIterator<Item = WorkerHttpResponse>) -> Self {
		Self { answers: Mutex::new(answers.into_iter().map(Ok).collect()), sent: Mutex::default() }
	}

	/// What was sent, as method, address, header names and body.
	fn sent(&self) -> Vec<(String, String, Vec<String>, Vec<u8>)> {
		let sent = self.sent.lock().unwrap();
		sent.iter()
			.map(|request| {
				let names = request.headers.iter().map(|header| header.name.clone()).collect();
				(request.method.clone(), request.url.clone(), names, request.body.clone())
			})
			.collect()
	}
}

#[async_trait::async_trait]
impl WorkerHttpClient for Scripted {
	async fn send(&self, request: WorkerHttpRequest) -> Result<WorkerHttpResponse, WorkerHttpError> {
		self.sent.lock().unwrap().push(request);
		let unanswered = WorkerHttpError::Failed { reason: "no answer was scripted".to_string() };
		self.answers.lock().unwrap().pop_front().unwrap_or(Err(unanswered))
	}
}

fn answer(status: u16, body: &str) -> WorkerHttpResponse {
	WorkerHttpResponse { status, headers: Vec::new(), body: body.as_bytes().to_vec() }
}

fn redirect(status: u16, location: &str) -> WorkerHttpResponse {
	let location = WorkerHttpHeader { name: "Location".to_string(), value: location.to_string() };
	WorkerHttpResponse { status, headers: vec![location], body: Vec::new() }
}

fn post(url: &str) -> HttpRequest {
	let headers = [("authorization", "Bearer secret"), ("content-type", "text/plain"), ("x-trace", "1")];
	HttpRequest {
		method: "POST".to_string(),
		url: url.to_string(),
		headers: headers.map(|(name, value)| (name.to_string(), value.to_string())).to_vec(),
		body: b"payload".to_vec(),
	}
}

/// Most bytes a body may have in these tests.
const LIMIT: usize = 64;

type Allowed = core::future::Ready<Result<bool, RequestError>>;

/// Allows the hosts named and no other.
fn only(hosts: &'static [&'static str]) -> impl Fn(String) -> Allowed {
	move |host| core::future::ready(Ok(hosts.contains(&host.as_str())))
}

fn sent(method: &str, url: &str, headers: &[&str], body: &[u8]) -> (String, String, Vec<String>, Vec<u8>) {
	let headers = headers.iter().map(ToString::to_string).collect();
	(method.to_string(), url.to_string(), headers, body.to_vec())
}

/// A product reaches only the hosts it was granted. A request to another must fail
/// before anything leaves the device, and so must an address that is no web address.
#[tokio::test]
async fn a_request_to_a_host_the_product_may_not_reach_is_never_sent() {
	let client = Scripted::answering([]);
	let allowed = only(&["api.example"]);

	let outcomes = [
		fetch(&allowed, &client, post("https://other.example/collect"), LIMIT).await,
		fetch(&allowed, &client, post("file:///etc/hosts"), LIMIT).await,
		fetch(&allowed, &client, post("not an address"), LIMIT).await,
	];

	assert_eq!(
		(outcomes, client.sent()),
		(
			[
				Err(RequestError::Denied("other.example".to_string())),
				Err(RequestError::NotAnAddress("file:///etc/hosts".to_string())),
				Err(RequestError::NotAnAddress("not an address".to_string())),
			],
			Vec::new()
		)
	);
}

/// The script receives the response whatever its status, with the address that answered.
#[tokio::test]
async fn an_allowed_request_is_sent_as_given_and_its_response_returned() {
	let client = Scripted::answering([answer(404, "missing")]);

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/items"), LIMIT).await;

	assert_eq!(
		(outcome, client.sent()),
		(
			Ok(HttpResponse {
				status: 404,
				status_text: String::new(),
				headers: Vec::new(),
				body: b"missing".to_vec(),
				url: "https://api.example/items".to_string(),
			}),
			vec![sent(
				"POST",
				"https://api.example/items",
				&["authorization", "content-type", "x-trace"],
				b"payload"
			)]
		)
	);
}

/// A redirect is where a granted host could send a product's request to one it was not
/// granted. The core follows redirects itself, so the next host is asked about, and the
/// request stops there when the product may not reach it.
#[tokio::test]
async fn a_redirect_to_a_host_the_product_may_not_reach_is_not_followed() {
	let client = Scripted::answering([redirect(302, "https://other.example/landing")]);

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/go"), LIMIT).await;

	assert_eq!(
		(outcome, client.sent().len()),
		(Err(RequestError::Denied("other.example".to_string())), 1)
	);
}

/// Following a redirect changes the request as the Fetch standard says: a POST becomes a
/// GET without its body after a 303, a 307 repeats it unchanged, and credentials meant
/// for one origin are not handed to another.
#[tokio::test]
async fn a_followed_redirect_changes_the_request_as_the_standard_says() {
	let client = Scripted::answering([
		redirect(307, "/moved"),
		redirect(303, "https://cdn.example/result?id=1"),
		answer(200, "done"),
	]);
	let allowed = only(&["api.example", "cdn.example"]);

	let outcome = fetch(allowed, &client, post("https://api.example/submit"), LIMIT).await;

	assert_eq!(
		(outcome.map(|response| (response.url, response.body)), client.sent()),
		(
			Ok(("https://cdn.example/result?id=1".to_string(), b"done".to_vec())),
			vec![
				sent(
					"POST",
					"https://api.example/submit",
					&["authorization", "content-type", "x-trace"],
					b"payload"
				),
				sent(
					"POST",
					"https://api.example/moved",
					&["authorization", "content-type", "x-trace"],
					b"payload"
				),
				sent("GET", "https://cdn.example/result?id=1", &["x-trace"], b""),
			]
		)
	);
}

/// Two addresses that redirect to each other must not keep a request going for ever.
#[tokio::test]
async fn a_request_that_keeps_being_redirected_fails() {
	let client = Scripted::answering((0..=MAX_REDIRECTS).map(|_| redirect(308, "/again")));

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/again"), LIMIT).await;

	assert_eq!(
		(outcome, client.sent().len()),
		(Err(RequestError::TooManyRedirects), MAX_REDIRECTS + 1)
	);
}

/// Bodies pass through the script's heap, which is bounded. One too large for it fails
/// the request: an outgoing one before it is sent, and an incoming one whatever the host
/// did about the limit it was given.
#[tokio::test]
async fn a_body_past_the_limit_fails_the_request() {
	let oversized = "x".repeat(LIMIT + 1);
	let client = Scripted::answering([answer(200, &oversized)]);
	let allowed = only(&["api.example"]);
	let upload = HttpRequest { body: oversized.clone().into_bytes(), ..post("https://api.example/up") };

	let outcomes = [
		fetch(&allowed, &client, upload, LIMIT).await,
		fetch(&allowed, &client, post("https://api.example/down"), LIMIT).await,
	];
	let limits_given: Vec<u64> =
		client.sent.lock().unwrap().iter().map(|request| request.max_response_bytes).collect();

	assert_eq!(
		(outcomes, limits_given),
		(
			[Err(RequestError::RequestTooLarge(LIMIT)), Err(RequestError::ResponseTooLarge(LIMIT))],
			vec![64]
		)
	);
}

/// What the host says went wrong is what the product's developer reads in the rejection.
#[tokio::test]
async fn a_request_the_host_could_not_make_fails_with_its_reason() {
	let client = Scripted::answering([]);

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/"), LIMIT).await;

	assert_eq!(outcome, Err(RequestError::Failed("no answer was scripted".to_string())));
}

/// The script's own checks run where the script can change them, and a faulty engine
/// can write any request. So the core itself refuses a method or a header that could
/// turn one request into another, and leaves out the headers that would name a host
/// other than the one the product was allowed to reach.
#[tokio::test]
async fn the_core_checks_the_method_and_headers_whatever_the_script_did() {
	let client = Scripted::answering([answer(200, "")]);
	let allowed = only(&["api.example"]);
	let with = |method: &str, name: &str, value: &str| HttpRequest {
		method: method.to_string(),
		headers: vec![(name.to_string(), value.to_string())],
		..post("https://api.example/")
	};
	let named_elsewhere = HttpRequest {
		headers: ["Host", "Content-Length", "Cookie", "Sec-Fetch-Site", "Proxy-Authorization", "X-Kept"]
			.map(|name| (name.to_string(), "other.example".to_string()))
			.to_vec(),
		..post("https://api.example/")
	};

	let refused = [
		fetch(&allowed, &client, with("GET /other HTTP/1.1\r\nHost: x", "x-a", "1"), LIMIT).await,
		fetch(&allowed, &client, with("connect", "x-a", "1"), LIMIT).await,
		fetch(&allowed, &client, with("POST", "x-a", "1\r\nHost: other.example"), LIMIT).await,
		fetch(&allowed, &client, with("POST", "x a", "1"), LIMIT).await,
	];
	let sent_before = client.sent().len();
	let outcome = fetch(&allowed, &client, named_elsewhere, LIMIT).await;

	assert_eq!(
		(refused, sent_before, outcome.map(|response| response.status), client.sent()),
		(
			[
				Err(RequestError::Method("GET /other HTTP/1.1\r\nHost: x".to_string())),
				Err(RequestError::Method("connect".to_string())),
				Err(RequestError::Header("x-a".to_string())),
				Err(RequestError::Header("x a".to_string())),
			],
			0,
			Ok(200),
			vec![sent("POST", "https://api.example/", &["X-Kept"], b"payload")]
		)
	);
}

/// A permission the core could not read is not a refusal by the user, and the product's
/// developer must be able to tell the two apart.
#[tokio::test]
async fn a_permission_that_cannot_be_read_fails_the_request_as_such() {
	let client = Scripted::answering([]);
	let unread = |_host| {
		core::future::ready(Err(RequestError::PermissionUnread("storage failed".to_string())))
	};

	let outcome = fetch(unread, &client, post("https://api.example/"), LIMIT).await;

	assert_eq!(
		(outcome, client.sent()),
		(Err(RequestError::PermissionUnread("storage failed".to_string())), Vec::new())
	);
}
