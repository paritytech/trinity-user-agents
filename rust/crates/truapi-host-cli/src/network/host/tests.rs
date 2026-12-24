use trinity_stack::Pointer;
use truapi::platform::StackAnswerError;

use crate::{chain::ChainBackend, stack_descriptor::FETCH_TIMEOUT};

use super::{
	super::testing::{edit_descriptor, serve_stack_and_light_specs, served_etag, stack_source},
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
		ChainBackend::Rpc,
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
		ChainBackend::Rpc,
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
	let fetch = |backend| {
		let host = CliStackHost::new(pointer.clone(), backend, FETCH_TIMEOUT);
		let request =
			StackFetchRequest { url: url.clone(), if_none_match: None, max_bytes: 1 << 20 };
		async move { host.fetch_stack_descriptor(request).await.is_ok() }
	};

	assert_eq!(
		(fetch(ChainBackend::Rpc).await, fetch(ChainBackend::LightClient).await),
		(true, false)
	);
}

/// The host hands over a body past the request's cap as it came, and the core
/// refuses it.
#[tokio::test]
async fn a_body_past_the_request_cap_is_refused() {
	let (server, _) = serve_stack_and_light_specs(vec![edit_descriptor(|_| {})]).await;
	let url = format!("{server}/stack.json");
	let host =
		CliStackHost::new(Pointer::new(&url, None).unwrap(), ChainBackend::Rpc, FETCH_TIMEOUT);
	let request = StackFetchRequest { url: url.clone(), if_none_match: None, max_bytes: 10 };

	let answer = host.fetch_stack_descriptor(request.clone()).await.expect("the server answers");

	assert_eq!(answer.into_response(&request).err(), Some(StackAnswerError::TooLarge(10)));
}

/// The CLI reads RPC URLs and services once, when the command starts, and the
/// core asks for no restart when only they move. A run that kept going on an
/// endpoint the newer copy dropped, or on a service it moved, would give no
/// hint that the copy has the fix, so that is reported, naming what moved. A
/// light-client run never connects to its picked URLs, so it hears only about
/// services. A republish that only adds an endpoint, or moves nothing, keeps
/// the run's endpoints listed and is not reported.
#[test]
fn a_newer_copy_that_moves_a_route_is_reported() {
	let started = edit_descriptor(|_| {});
	let started_on = routes(&serde_json::from_slice(&started).expect("a descriptor"))
		.expect("the bundled copy runs");
	let people = started_on.chains.people.ws.clone();
	let pointer = Pointer::new("https://stack.example/stack.json", None).expect("a pointer");
	let host = |backend| {
		CliStackHost::new(pointer.clone(), backend, FETCH_TIMEOUT).started_on(started_on.clone())
	};
	let (over_rpc, on_light_client) = (host(ChainBackend::Rpc), host(ChainBackend::LightClient));
	let moved = edit_descriptor(|descriptor| {
		let chains = descriptor["chains"].as_array_mut().expect("chains is an array");
		let people = chains.iter_mut().find(|chain| chain["role"] == "People").expect("People");
		people["rpc"] = serde_json::json!(["wss://moved.example"]);
	});
	let dub_moved = edit_descriptor(|descriptor| {
		let services = descriptor["services"].as_array_mut().expect("services is an array");
		let dub = services.iter_mut().find(|service| service["kind"] == "dub").expect("dub");
		dub["urls"] = serde_json::json!(["https://moved-dub.example/"]);
	});
	let pop_controller_moved = edit_descriptor(|descriptor| {
		descriptor["dotns"]["popController"] = format!("0x{}", "11".repeat(20)).into();
	});
	let added = edit_descriptor(|descriptor| {
		let chains = descriptor["chains"].as_array_mut().expect("chains is an array");
		let people = chains.iter_mut().find(|chain| chain["role"] == "People").expect("People");
		people["rpc"]
			.as_array_mut()
			.expect("rpc is an array")
			.insert(0, "wss://added.example".into());
	});
	let appended = edit_descriptor(|descriptor| {
		let chains = descriptor["chains"].as_array_mut().expect("chains is an array");
		let people = chains.iter_mut().find(|chain| chain["role"] == "People").expect("People");
		people["rpc"]
			.as_array_mut()
			.expect("rpc is an array")
			.push("wss://appended.example".into());
	});
	let republished = edit_descriptor(|descriptor| descriptor["sequence"] = 1_000.into());
	let moved_routes = |descriptor: Vec<u8>| {
		let descriptor = String::from_utf8(descriptor).expect("JSON is UTF-8");
		(over_rpc.moved_routes(&descriptor), on_light_client.moved_routes(&descriptor))
	};
	let both = |moved: &str| (Some(moved.to_owned()), Some(moved.to_owned()));

	assert_eq!(
		[moved, dub_moved, pop_controller_moved, added, appended, republished].map(moved_routes),
		[
			(Some(format!("no longer lists People's RPC URL {people}")), None),
			both("moves the dub service"),
			both("moves dotns.popController"),
			(None, None),
			(None, None),
			(None, None),
		]
	);
}

/// A run picks one endpoint per chain at random, and the refresh reports a
/// newer copy against the endpoints the run is on. A refresh that picked its
/// own would report a copy that drops an endpoint nobody connected to, and
/// miss one that drops the run's.
#[tokio::test]
async fn the_refresh_holds_the_endpoints_the_stack_runs_on() {
	let endpoints: Vec<String> =
		(0..64).map(|index| format!("wss://node-{index}.example")).collect();
	let copy = edit_descriptor(|descriptor| {
		descriptor["id"] = "imported".into();
		for chain in descriptor["chains"].as_array_mut().expect("chains is an array") {
			chain["rpc"] = endpoints.clone().into();
		}
	});
	let (server, _) = serve_stack_and_light_specs(vec![copy]).await;
	let state = tempfile::tempdir().expect("temporary directory");
	let source = stack_source(&format!("{server}/stack.json"), ChainBackend::Rpc, state.path());

	let stack = source.resolve().await.expect("the served copy runs");

	let started_on = stack.refresh.as_ref().and_then(|refresh| refresh.host.started_on.as_ref());
	assert_eq!(started_on.map(|routes| &routes.chains), Some(stack.chains()));
}
