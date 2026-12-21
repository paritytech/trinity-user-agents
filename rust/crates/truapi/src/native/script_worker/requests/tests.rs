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

/// Allows the hosts named and no other.
fn only(hosts: &'static [&'static str]) -> impl Fn(String) -> core::future::Ready<bool> {
	move |host| core::future::ready(hosts.contains(&host.as_str()))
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
		fetch(&allowed, &client, post("https://other.example/collect")).await,
		fetch(&allowed, &client, post("file:///etc/hosts")).await,
		fetch(&allowed, &client, post("not an address")).await,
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

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/items")).await;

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

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/go")).await;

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

	let outcome = fetch(allowed, &client, post("https://api.example/submit")).await;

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

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/again")).await;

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
	let oversized = "x".repeat(MAX_BODY_BYTES + 1);
	let client = Scripted::answering([answer(200, &oversized)]);
	let allowed = only(&["api.example"]);
	let upload = HttpRequest { body: oversized.clone().into_bytes(), ..post("https://api.example/up") };

	let outcomes = [
		fetch(&allowed, &client, upload).await,
		fetch(&allowed, &client, post("https://api.example/down")).await,
	];
	let limits_given: Vec<u64> =
		client.sent.lock().unwrap().iter().map(|request| request.max_response_bytes).collect();

	assert_eq!(
		(outcomes, limits_given),
		(
			[Err(RequestError::RequestTooLarge), Err(RequestError::ResponseTooLarge)],
			vec![MAX_BODY_BYTES as u64]
		)
	);
}

/// What the host says went wrong is what the product's developer reads in the rejection.
#[tokio::test]
async fn a_request_the_host_could_not_make_fails_with_its_reason() {
	let client = Scripted::answering([]);

	let outcome = fetch(only(&["api.example"]), &client, post("https://api.example/")).await;

	assert_eq!(outcome, Err(RequestError::Failed("no answer was scripted".to_string())));
}
