use trinity_stack::Pointer;
use truapi::platform::StackAnswerError;

use crate::stack_descriptor::FETCH_TIMEOUT;

use super::{
	super::testing::{edit_descriptor, serve_stack_and_light_specs, served_etag},
	*,
};

/// A copy the CLI cannot run is a failed fetch, so the core keeps the copy it
/// holds rather than store one every later command would fail on.
#[tokio::test]
async fn a_copy_the_cli_cannot_run_is_a_failed_fetch() {
	let without_dub = edit_descriptor(|descriptor| descriptor["services"] = serde_json::json!([]));
	let (server, _) = serve_stack_and_light_specs(vec![without_dub]).await;
	let url = format!("{server}/stack.json");
	let host = CliStackHost::new(
		Pointer::new(&url, None).expect("a loopback pointer"),
		LightSpecs::NotRequired,
		FETCH_TIMEOUT,
	);
	let request = StackFetchRequest { url, if_none_match: None, max_bytes: 1024 * 1024 };

	let refused = host.fetch_stack_descriptor(request).await.err().map(|error| error.reason);

	assert!(refused.is_some_and(|reason| reason.contains("no dub service")));
}

/// A server that has not changed the descriptor answers `304`, so an hourly
/// fetch costs no download. The host sends the `ETag` it was last given.
#[tokio::test]
async fn an_unchanged_descriptor_is_answered_not_modified() {
	let (server, _) = serve_stack_and_light_specs(vec![edit_descriptor(|_| {})]).await;
	let url = format!("{server}/stack.json");
	let host = CliStackHost::new(
		Pointer::new(&url, None).expect("a loopback pointer"),
		LightSpecs::NotRequired,
		FETCH_TIMEOUT,
	);
	let request = |if_none_match: Option<String>| StackFetchRequest {
		url: url.clone(),
		if_none_match,
		max_bytes: 1024 * 1024,
	};

	let first = host.fetch_stack_descriptor(request(None)).await.expect("the server answers");
	let again = host
		.fetch_stack_descriptor(request(first.etag.clone()))
		.await
		.expect("the server answers");

	assert_eq!((first.status, first.etag, again.status), (200, Some(served_etag(0)), 304));
}

/// The host refuses a copy without light specs only when this run is on the
/// light client, so an RPC run keeps a copy it can run.
#[tokio::test]
async fn the_host_needs_light_specs_only_on_the_light_client() {
	let without_specs = edit_descriptor(|descriptor| {
		for chain in descriptor["chains"].as_array_mut().expect("chains is an array") {
			chain.as_object_mut().expect("a chain is an object").remove("lightSpec");
		}
	});
	let (server, _) = serve_stack_and_light_specs(vec![without_specs]).await;
	let url = format!("{server}/stack.json");
	let pointer = Pointer::new(&url, None).expect("a loopback pointer");
	let fetch = |light_specs| {
		let host = CliStackHost::new(pointer.clone(), light_specs, FETCH_TIMEOUT);
		let request =
			StackFetchRequest { url: url.clone(), if_none_match: None, max_bytes: 1 << 20 };
		async move { host.fetch_stack_descriptor(request).await.is_ok() }
	};

	assert_eq!(
		(fetch(LightSpecs::NotRequired).await, fetch(LightSpecs::Required).await),
		(true, false)
	);
}

/// The host hands over a body past the request's cap as it came, and the core
/// refuses it.
#[tokio::test]
async fn a_body_past_the_request_cap_is_refused() {
	let (server, _) = serve_stack_and_light_specs(vec![edit_descriptor(|_| {})]).await;
	let url = format!("{server}/stack.json");
	let host = CliStackHost::new(
		Pointer::new(&url, None).unwrap(),
		LightSpecs::NotRequired,
		FETCH_TIMEOUT,
	);
	let request = StackFetchRequest { url: url.clone(), if_none_match: None, max_bytes: 10 };

	let answer = host.fetch_stack_descriptor(request.clone()).await.expect("the server answers");

	assert_eq!(answer.into_response(&request).err(), Some(StackAnswerError::TooLarge(10)));
}

/// The CLI reads RPC URLs and services once, when the command starts, and the
/// core asks for no restart when only they move. A run that kept going on the
/// old endpoints would give no hint that a newer copy has the fix, so a moved
/// endpoint is reported. A republish that moves nothing is not.
#[test]
fn a_newer_copy_that_moves_an_endpoint_is_reported() {
	let started = edit_descriptor(|_| {});
	let started_on = routes(&serde_json::from_slice(&started).expect("a descriptor"))
		.expect("the bundled copy runs");
	let pointer = Pointer::new("https://stack.example/stack.json", None).expect("a pointer");
	let host =
		CliStackHost::new(pointer, LightSpecs::NotRequired, FETCH_TIMEOUT).started_on(started_on);
	let moved = edit_descriptor(|descriptor| {
		let chains = descriptor["chains"].as_array_mut().expect("chains is an array");
		let people = chains.iter_mut().find(|chain| chain["role"] == "People").expect("People");
		people["rpc"] = serde_json::json!(["wss://moved.example"]);
	});
	let republished = edit_descriptor(|descriptor| descriptor["sequence"] = 1_000.into());
	let moves = |descriptor: Vec<u8>| {
		host.moves_routes(&String::from_utf8(descriptor).expect("JSON is UTF-8"))
	};

	assert_eq!((moves(moved), moves(republished)), (true, false));
}
