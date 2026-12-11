mod public_profile;

use super::*;
use crate::{
	PairedSsoPeer,
	bindings::tests::*,
	platform::ExecutableKind,
};
use std::sync::Arc;

/// The runtime owns its log sink, so core warnings reach the callbacks it was built with.
#[test]
fn the_runtime_forwards_core_warnings_to_its_callbacks() {
	let callbacks = Arc::new(EventCallbacks::new());
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let host = TestHost::with_runtime_config(callbacks.clone(), config)
		.expect("host runtime config should be valid");

	crate::logging::testing::forward(
		host.runtime.host._host_sink.as_ref().expect("native log sink"),
		markers::TRACING_WARN.target,
		"chain call failed",
	);

	let logs = callbacks.logs.lock().unwrap();
	assert!(
		logs.contains(&(markers::TRACING_WARN.target.to_string(), "chain call failed".to_string())),
		"{logs:?}"
	);
}

#[test]
fn the_native_runtime_installs_the_pairing_observer() {
	struct Inert;
	impl crate::DevicePairingObserver for Inert {
		fn device_paired(&self, _device: PairedSsoPeer) {}
	}

	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");

	assert!(!host.runtime.host.runtime.set_device_pairing_observer(Arc::new(Inert)));
}

#[test]
fn the_runtime_opens_the_core_database_at_startup() {
	// Durable work resumes as soon as the runtime exists, so the database
	// has to be open before the first call reaches it.
	let dir = tempfile::tempdir().unwrap();
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			database_directory: dir.path().to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	)
	.expect("host runtime config should be valid");

	let status = futures::executor::block_on(host.core_database_status())
		.expect("the core database is open");

	let file = dir.path().canonicalize().unwrap().join(crate::store::CORE_DB_FILE);
	assert_eq!(
		status.path,
		Some(file.to_string_lossy().into_owned()),
		"the database lives in the configured directory"
	);
}

/// Rows a previous process left live are decided by recovery, so the
/// host has to be asked for its background task as soon as the runtime
/// exists.
#[test]
fn durable_work_left_by_a_previous_process_is_reported_at_startup() {
	let dir = tempfile::tempdir().unwrap();
	let previous = futures::executor::block_on(Db::open(core_db_config(dir.path()))).unwrap();
	futures::executor::block_on(previous.write(|tx| {
		tx.execute(
			"INSERT INTO durable_tx (domain, tx_hash, birth_number, period, status)
             VALUES ('nft', zeroblob(32), 0, 64, 'PENDING')",
			[],
		)?;
		Ok(())
	}))
	.unwrap();
	futures::executor::block_on(previous.close()).unwrap();
	let callbacks = Arc::new(EventCallbacks::new());

	let _host = TestHost::with_runtime_config(
		callbacks.clone(),
		HostRuntimeConfig {
			database_directory: dir.path().to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	)
	.expect("host runtime config should be valid");

	crate::test_support::wait_until(
		|| *callbacks.durable_work.lock().unwrap() == vec![true],
		"the host is told durable work is pending",
	);
}

#[test]
fn durable_recovery_returns_once_nothing_is_live() {
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");

	assert!(futures::executor::block_on(host.run_durable_recovery()).is_ok());
}

#[test]
fn a_missing_database_directory_fails_runtime_creation() {
	// A wrong directory must stop the host at startup, not surface later
	// as durable work that cannot be recorded.
	let dir = tempfile::tempdir().unwrap();
	let missing = dir.path().join("absent");

	let result = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			database_directory: missing.to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	);

	assert!(matches!(result, Err(NativeRuntimeConfigError::DatabaseUnavailable { .. })));
}

/// A host opens an execution only under an id its stack serves, so the host
/// and the core never hold two ids for one product. A name under another
/// network's TLD gets no runtime. Neither does a name under `dot` on a stack
/// with a TLD of its own, and the refusal names the id to open instead.
#[test]
fn an_execution_opens_only_for_a_product_the_stack_serves() {
	let callbacks = Arc::new(EventCallbacks::new());
	let open_on = |tld: &str, product_id: &str| {
		let descriptor =
			crate::test_support::test_descriptor(tld, [0xa2; 32], [0xbb; 32], [0xcc; 32]);
		let config = HostRuntimeConfig {
			stack: native_bundled_stack(&descriptor, serde_json::json!({ "allowed": true })),
			local_session_secret: None,
			local_session_lite_username: None,
			..native_host_runtime_config()
		};
		TestHost::with_runtime_config(callbacks.clone(), config)
			.expect("host runtime config should be valid")
			.open_product_execution(
				callbacks.clone(),
				None,
				None,
				native_execution_config(product_id, ExecutableKind::App),
			)
			.map(|_| ())
	};
	let refused =
		|reason: &str| Err(NativeRuntimeConfigError::Invalid { reason: reason.to_string() });

	assert_eq!(
		[
			open_on("dot", "myapp.dot"),
			open_on("paseo", "myapp.paseo"),
			open_on("paseo", "myapp.dot"),
			open_on("paseo", "myapp.elsewhere"),
		],
		[
			Ok(()),
			Ok(()),
			refused(
				"the paseo stack serves no product under the id myapp.dot, which names its \
				 product myapp.paseo"
			),
			refused("the paseo stack serves no product under the id myapp.elsewhere"),
		]
	);
}

/// A worker claim under an id the stack does not serve holds nothing. The
/// worker can never open, so a reference would make the host retry it
/// forever. On a `paseo` stack that goes for a name under `dot` as well as for
/// another network's id: the host claims the worker under the id it opens.
#[test]
fn a_worker_claim_for_an_unserved_product_starts_nothing() {
	let callbacks = Arc::new(EventCallbacks::new());
	let descriptor =
		crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]);
	let host = TestHost::with_runtime_config(
		callbacks.clone(),
		HostRuntimeConfig {
			stack: native_bundled_stack(&descriptor, serde_json::json!({ "allowed": false })),
			..native_host_runtime_config()
		},
	)
	.expect("host runtime config should be valid");

	let _unserved = host.claim_worker(ProductId::for_test("shared.elsewhere"));
	let _under_dot = host.claim_worker(ProductId::for_test("shared.dot"));
	let _served = host.claim_worker(ProductId::for_test("shared.paseo"));

	assert_eq!(
		*callbacks.worker_demand.lock().expect("worker demand mutex poisoned"),
		vec![(ProductId::for_test("shared.paseo"), crate::WorkerTransition::Start)]
	);
}

/// The sink a runtime installs carries events as well as lines, so a host that
/// implements the structured callback is handed what the core emits under a
/// marker rather than a line it would have to parse.
#[test]
fn the_runtime_sink_forwards_an_event_to_the_host() {
	use crate::logging::{CoreAttribute, CoreAttributeValue, HostSink as _};

	let callbacks = Arc::new(EventCallbacks::new());
	let held: Arc<dyn HostCallbacks> = callbacks.clone();
	let sink = CallbackSink { callbacks: Arc::downgrade(&held) };
	let attributes = vec![CoreAttribute {
		key: "outcome".to_string(),
		value: CoreAttributeValue::Text { value: "sent".to_string() },
	}];

	sink.event(crate::markers::CORE_STARTED.target, attributes.clone());

	assert_eq!(
		*callbacks.events.lock().expect("events mutex poisoned"),
		vec![(crate::markers::CORE_STARTED.target.to_string(), attributes)],
	);
}

/// A host being torn down must not be resurrected by traffic already in
/// flight, so the sink holds its callbacks weakly on the event path too.
#[test]
fn the_runtime_sink_drops_an_event_for_a_host_that_has_gone() {
	use crate::logging::HostSink as _;

	let callbacks = Arc::new(EventCallbacks::new());
	let held: Arc<dyn HostCallbacks> = callbacks.clone();
	let sink = CallbackSink { callbacks: Arc::downgrade(&held) };
	let watch = Arc::downgrade(&held);
	drop(held);
	drop(callbacks);
	assert!(watch.upgrade().is_none(), "the host outlived both of the test's handles");

	sink.event(crate::markers::CORE_STARTED.target, Vec::new());

	assert!(watch.upgrade().is_none(), "the sink resurrected a host that had gone");
}
