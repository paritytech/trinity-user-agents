use super::{NativeProductExecution, open, running, setup};
use crate::{WsBridgeStartError, latest, native::runtime::NativeBridge, test_support};

fn interpreter_exited(owner: &NativeProductExecution) -> impl Fn() -> bool + use<> {
	let bridge = owner.transport.bridge.lock().unwrap();
	let Some(NativeBridge::QuickJs(worker)) = &*bridge else {
		panic!("expected an in-process interpreter");
	};
	worker.exited()
}

#[test]
fn an_idle_module_can_receive_its_first_host_call_without_initiating_a_call() {
	let (host, engine, product) = setup();
	let claim = host.claim_worker(product.clone()).unwrap();
	let owner = open(&engine.latest()).unwrap();
	let source = br#"
		for (const name of ["window", "document", "fetch", "WebSocket", "setTimeout", "console", "__truapiConnect"]) {
			if (name in globalThis) throw Error("unexpected worker global " + name);
		}
		truapi.renderer.onRender((request, send) => {
			send({ tag: "String", value: { text: "ready" } });
			while (true) {}
		});
	"#;
	owner.start_quick_js_worker("worker.js".into(), source.to_vec()).unwrap();
	test_support::wait_until(|| running(&host, &product).is_some(), "QuickJS worker ready");
	let execution = running(&host, &product).unwrap();
	let mut render = execution
		.render_stream(latest::ProductRendererRenderRequest {
			context: latest::RenderContext::PocketCard { card_id: "echo".into() },
			payload: Vec::new(),
		})
		.unwrap();
	assert_eq!(
		test_support::next(&mut render).unwrap().unwrap(),
		latest::RendererNode::String { text: "ready".into() }
	);
	std::assert_matches!(owner.start_ws_bridge(0), Err(WsBridgeStartError::AlreadyRunning));
	let exited = interpreter_exited(&owner);
	claim.release();
	drop(render);
	test_support::wait_until(exited, "releasing the worker interrupts executing JavaScript");
	assert_eq!(running(&host, &product), None);
	assert!(
		owner.start_quick_js_worker("stale.js".into(), Vec::new()).is_err(),
		"a released attempt cannot start another interpreter"
	);
}

#[test]
fn release_during_top_level_await_never_publishes_the_execution() {
	let (host, engine, product) = setup();
	let claim = host.claim_worker(product.clone()).unwrap();
	let owner = open(&engine.latest()).unwrap();
	owner
		.start_quick_js_worker("await.js".into(), b"await new Promise(() => {});".to_vec())
		.unwrap();
	let execution = owner.worker.as_ref().unwrap();
	test_support::wait_until(|| execution.is_connected(), "the SDK handshake completed");
	assert_eq!(running(&host, &product), None);
	let exited = interpreter_exited(&owner);
	claim.release();
	test_support::wait_until(exited, "release wakes the interpreter during top-level await");
}

#[test]
fn a_rejected_entry_retires_the_attempt_and_allows_a_retry() {
	let (host, engine, product) = setup();
	let _claim = host.claim_worker(product.clone()).unwrap();
	let attempt = engine.latest();
	let owner = open(&attempt).unwrap();
	owner
		.start_quick_js_worker(
			"broken.js".into(),
			b"await Promise.reject(new Error('bad entry'));".to_vec(),
		)
		.unwrap();
	test_support::wait_until(
		|| !engine.stops.lock().unwrap().is_empty(),
		"the failed worker stopped",
	);
	assert_eq!(*engine.stops.lock().unwrap(), [attempt.id()]);
	assert_eq!(running(&host, &product), None);
	test_support::wait_until(|| engine.latest().id() != attempt.id(), "the manager retried");
	let fresh = open(&engine.latest()).unwrap();
	fresh.start_quick_js_worker("empty.js".into(), Vec::new()).unwrap();
	test_support::wait_until(
		|| running(&host, &product).is_some(),
		"the replacement completed its handshake",
	);
}
