mod public_profile;
mod workers;

use super::*;
use crate::{
	CoreRemoteConfig, CoreRemoteConfigValue, PairedSsoPeer,
	native::{BundledStack, HostRuntimeConfig, tests::*},
	nft::PurseId,
	platform::{PermissionAuthorizationRequest, PermissionAuthorizationStatus, PermissionDecision},
	store::{Db, core_db_config},
};
use futures::stream::StreamExt;
use std::sync::{Arc, atomic::Ordering};
use truapi::v01;

/// The runtime owns its log sink, so core warnings reach the callbacks it was built with.
#[test]
fn the_runtime_forwards_core_warnings_to_its_callbacks() {
	let callbacks = Arc::new(EventCallbacks::new());
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let host = native_host_runtime(callbacks.clone(), config);

	crate::logging::testing::forward(
		&host._host_sink,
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
fn a_worker_write_reaches_a_storage_subscription_in_the_products_other_execution() {
	let callbacks = Arc::new(EventCallbacks::new());
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let (host, _claim, worker) = claimed_worker(
		config,
		CoreRemoteConfigStore::open(None),
		"myapp.dot",
		callbacks.clone(),
		None,
	);
	let screen = open_app(&host, callbacks.clone(), "myapp.dot");

	let key = "myapp.dot/progress".to_string();
	let mut subscription = screen.transport.adapters.platform.subscribe_storage(key.clone());
	assert_eq!(
		futures::executor::block_on(futures::StreamExt::next(&mut subscription)),
		Some(Ok(v01::HostLocalStorageChangeItem { value: None })),
		"a subscription opens on the key's current value"
	);

	futures::executor::block_on(worker.transport.adapters.platform.write(key, vec![9]))
		.expect("write");

	assert_eq!(
		futures::FutureExt::now_or_never(futures::StreamExt::next(&mut subscription)),
		Some(Some(Ok(v01::HostLocalStorageChangeItem { value: Some(vec![9]) }))),
		"the screen and the worker share one storage namespace, so a write in one \
         reaches a subscription in the other"
	);
}

#[test]
fn a_host_pushed_storage_change_reaches_the_products_subscription() {
	let callbacks = Arc::new(EventCallbacks::new());
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let host = native_host_runtime(callbacks.clone(), config);
	let execution = open_app(&host, callbacks.clone(), "myapp.dot");

	let key = "myapp.dot/progress".to_string();
	let mut subscription = execution.transport.adapters.platform.subscribe_storage(key.clone());
	assert_eq!(
		futures::executor::block_on(futures::StreamExt::next(&mut subscription)),
		Some(Ok(v01::HostLocalStorageChangeItem { value: None })),
		"a subscription opens on the key's current value"
	);

	execution.notify_storage_changed(key, Some(vec![7]));

	assert_eq!(
		futures::FutureExt::now_or_never(futures::StreamExt::next(&mut subscription)),
		Some(Some(Ok(v01::HostLocalStorageChangeItem { value: Some(vec![7]) }))),
		"a change the host made itself still reaches the product"
	);
}

/// Two stacks a person switches between share the host's three stores, so what
/// one stored must not be read, listed or cleared on the other.
///
/// The bundled stack's keys are the ones installed apps already have. An
/// imported stack's keys must not change between releases either, or the app
/// loses its data.
#[test]
fn stacks_that_share_a_hosts_stores_keep_their_data_apart() {
	use crate::platform::{CoreStorageKey, ProductStorageKey, ProductStorageScope};

	let callbacks = Arc::new(EventCallbacks::new());
	let run = |stack: BundledStack, database_directory: &tempfile::TempDir| {
		native_host_runtime(
			callbacks.clone(),
			HostRuntimeConfig {
				stack,
				database_directory: database_directory.path().to_string_lossy().into_owned(),
				local_session_secret: None,
				local_session_lite_username: None,
				..native_host_runtime_config()
			},
		)
	};
	let bundled_directory = tempfile::tempdir().expect("a temporary directory");
	let bundled_host = run(importing_stack(true, None), &bundled_directory);
	let bundled_app = open_app(&bundled_host, callbacks.clone(), "myapp.paseo");
	let bundled = &bundled_app.transport.adapters.platform;

	let imported_directory = tempfile::tempdir().expect("a temporary directory");
	let imported_stack = importing_stack(true, Some(unsigned_link()));
	import(imported_stack.clone(), imported_directory.path(), importable_descriptor("testnet"))
		.expect("the stack imports");
	let imported_host = run(imported_stack, &imported_directory);
	let imported_app = open_app(&imported_host, callbacks.clone(), "myapp.testnet");
	let imported = &imported_app.transport.adapters.platform;

	let secrets = |app: &NativeProductExecution| {
		app.admin()
			.product_runtime()
			.connection()
			.services()
			.encrypted_storage()
			.expect("a native runtime has encrypted storage")
	};
	let (bundled_secrets, imported_secrets) = (secrets(&bundled_app), secrets(&imported_app));
	let product = ProductId::for_test("myapp.testnet");
	let theme =
		ProductStorageKey::new(product.clone(), ProductStorageScope::Anonymous, "theme").encode();
	let own_keys = ProductStorageKey::owner_prefix(&product);

	futures::executor::block_on(async {
		imported.write(theme.clone(), vec![1]).await.expect("the write lands");
		imported
			.write_core_storage(CoreStorageKey::FundingSupport, vec![1])
			.await
			.expect("the write lands");
		imported_secrets
			.write_encrypted(b"secret", &[1])
			.await
			.expect("the write lands");

		assert_eq!(
			(
				bundled.read(theme.clone()).await,
				bundled.keys(own_keys.clone()).await,
				bundled.read_core_storage(CoreStorageKey::FundingSupport).await,
				bundled_secrets.read_encrypted(b"secret").await,
			),
			(Ok(None), Ok(Vec::new()), Ok(None), Ok(None)),
			"the bundled stack finds nothing of the imported one's"
		);

		bundled.write(theme.clone(), vec![2]).await.expect("the write lands");
		let stored: Vec<String> =
			callbacks.product_values.lock().unwrap().keys().cloned().collect();
		assert_eq!(
			stored,
			[
				format!("stack-f3c80d5bebf0a4095681a31ceee4947e:{theme}"),
				"truapi:product-storage:v2:13:myapp.testnet:anonymous:theme".to_owned(),
			],
			"installed apps have their values under these keys, so a change loses them"
		);
		let cleared_prefix = format!("stack-f3c80d5bebf0a4095681a31ceee4947e:{own_keys}");
		let owners: Vec<_> = stored
			.into_iter()
			.chain([cleared_prefix])
			.map(crate::native::product_storage_key_owner)
			.collect();
		assert_eq!(
			owners,
			[Some(product.clone()), Some(product.clone()), Some(product.clone())],
			"a host with a store per product finds it on either stack, by a key or a prefix to clear"
		);

		assert_eq!(
			(
				imported.keys(own_keys).await,
				imported.read_core_storage(CoreStorageKey::FundingSupport).await,
				imported_secrets.read_encrypted(b"secret").await,
			),
			(Ok(vec![theme.clone()]), Ok(Some(vec![1])), Ok(Some(vec![1].into()))),
			"the imported stack finds its own under the keys it wrote them with"
		);

		imported_host
			.clear_product_state(product)
			.await
			.expect("the product's state clears");
		assert_eq!(
			(imported.read(theme.clone()).await, bundled.read(theme.clone()).await),
			(Ok(None), Ok(Some(vec![2]))),
			"a product cleared on the imported stack keeps its values on the bundled one"
		);

		let slot = CoreStorageKey::FundingSupport;
		imported.write(theme.clone(), vec![1]).await.expect("the write lands");
		bundled
			.write_core_storage(slot.clone(), vec![2])
			.await
			.expect("the write lands");
		bundled_secrets.write_encrypted(b"secret", &[2]).await.expect("the write lands");

		imported.clear(theme.clone()).await.expect("the value clears");
		imported.clear_core_storage(slot.clone()).await.expect("the slot clears");
		imported_secrets.delete_encrypted(b"secret").await.expect("the secret goes");
		assert_eq!(
			(
				imported.read(theme.clone()).await,
				imported.read_core_storage(slot.clone()).await,
				imported_secrets.read_encrypted(b"secret").await,
			),
			(Ok(None), Ok(None), Ok(None)),
			"the imported stack's own values are gone"
		);
		assert_eq!(
			(
				bundled.read(theme).await,
				bundled.read_core_storage(slot).await,
				bundled_secrets.read_encrypted(b"secret").await,
			),
			(Ok(Some(vec![2])), Ok(Some(vec![2])), Ok(Some(vec![2].into()))),
			"a delete on the imported stack must not sign the person out of the bundled one"
		);
	});
}

/// The runtime installs its own observer, so a host cannot be left with a
/// pairing nobody forwards.
#[test]
fn the_native_runtime_installs_the_pairing_observer() {
	struct Inert;
	impl crate::DevicePairingObserver for Inert {
		fn device_paired(&self, _device: PairedSsoPeer) {}
	}

	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());

	assert!(!host.runtime.set_device_pairing_observer(Arc::new(Inert)));
}

#[test]
fn a_renderer_action_reaches_the_product_that_rendered_it() {
	let (_host, _claim, execution) = claimed_worker(
		native_host_runtime_config(),
		CoreRemoteConfigStore::open(None),
		"chat.dot",
		Arc::new(EventCallbacks::new()),
		None,
	);

	let admin = execution.admin();
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::with_request_id("renderer-1".to_string()),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));

	let published = truapi::latest::HostRendererActionSubscribeItem {
		context: truapi::latest::RenderContext::ChatMessage {
			room_id: "support".to_string(),
			message_id: "message-1".to_string(),
			message_type: "vote".to_string(),
		},
		action_id: "approve".to_string(),
		payload: Vec::new(),
	};
	execution
		.worker
		.as_ref()
		.expect("a worker's owning handle holds its execution")
		.publish_renderer_action(published.clone())
		.expect("a Worker execution may publish renderer actions");

	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	let delivered = match actions.poll_next_unpin(&mut cx) {
		core::task::Poll::Ready(Some(item)) => item,
		other => panic!("a published renderer action must be ready, got {other:?}"),
	};
	let delivered = delivered.expect("expected a renderer action item");
	assert_eq!(truapi::versioned::IntoLatest::into_latest(delivered), published);
	// The scanner checks taps on a connection, while hosts publish them here.
	assert!(admin.product_runtime().connection().recently_tapped());
}

fn materials_worker()
-> (Arc<NativeTrUApiHostRuntime>, Arc<crate::WorkerHold>, Arc<NativeProductExecution>) {
	claimed_worker(
		native_host_runtime_config(),
		materials_remote_config_store(),
		"cards.dot",
		Arc::new(EventCallbacks::new()),
		None,
	)
}

/// A shut execution's products hear of no more failures.
#[test]
fn shutting_an_execution_down_closes_its_failure_stream() {
	let (_host, _claim, execution) = materials_worker();
	let admin = execution.admin();

	execution.shutdown();
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::with_request_id("failures-2".to_string()),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));

	std::assert_matches!(crate::test_support::next(&mut failures), Some(Err(_)));
}

#[test]
fn an_expanded_card_request_reaches_only_the_execution_that_made_it() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let widget_with_callbacks = |product_id: &str| {
		let callbacks = Arc::new(EventCallbacks::new());
		let execution = open_widget(&host, callbacks.clone(), product_id);
		(execution, callbacks)
	};
	let (card, card_callbacks) = widget_with_callbacks("card.dot");
	let (_other, other_callbacks) = widget_with_callbacks("other.dot");

	let admin = card.admin();
	let reply = futures::executor::block_on(truapi::api::ExpandedCard::set_card_covered(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::default(),
		truapi::latest::HostExpandedCardSetCardCoveredRequest { covered: true }.into(),
	));

	let turned = futures::executor::block_on(truapi::api::ExpandedCard::turn_card(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::default(),
		truapi::latest::HostExpandedCardTurnCardRequest {
			side: truapi::latest::PocketCardSide::Back,
		}
		.into(),
	));

	assert!(
		reply.is_ok() && turned.is_ok(),
		"the card's own host applied both: {reply:?} {turned:?}"
	);
	assert_eq!(
		(card_callbacks.cover_requests(), card_callbacks.turn_requests()),
		(vec![true], vec![truapi::latest::PocketCardSide::Back])
	);
	assert!(
		other_callbacks.cover_requests().is_empty() && other_callbacks.turn_requests().is_empty(),
		"another product's card must not be asked to cover or turn"
	);
}

#[test]
fn product_execution_routes_chain_events_to_shared_and_scoped_services() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let execution = open_app(&host, Arc::new(EventCallbacks::new()), "chain.dot");
	let mut shared_responses = host.events.register_chain(41, 0).unwrap();
	let mut scoped_responses = execution.events.register_chain(41, 0).unwrap();
	let response = r#"{"jsonrpc":"2.0","id":"truapi:1","result":true}"#.to_string();

	execution.notify_chain_response(41, response.clone());

	assert_eq!(futures::executor::block_on(shared_responses.next()), Some(response.clone()));
	assert_eq!(futures::executor::block_on(scoped_responses.next()), Some(response));

	execution.notify_chain_closed(41);
	assert_eq!(futures::executor::block_on(shared_responses.next()), None);
	assert_eq!(futures::executor::block_on(scoped_responses.next()), None);
}

/// An execution's close reaches both buses, so it necessarily misses one of
/// them. That miss must not read as a close racing a connect, or every
/// close an execution makes invalidates the shared bus's in-flight
/// connects and they fail with "chain connection closed during setup".
#[test]
fn an_execution_close_does_not_invalidate_shared_bus_connects() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let execution = open_app(&host, Arc::new(EventCallbacks::new()), "chain.dot");

	// A connect on the shared bus reads the generation, then an unrelated
	// execution connection closes while it is still in flight.
	let generation = host.events.chain_close_generation();
	let _scoped = execution.events.register_chain(7, 0).expect("scoped registration");
	execution.notify_chain_closed(7);

	assert_eq!(
		host.events.chain_close_generation(),
		generation,
		"an execution's close bumped the shared bus generation",
	);
	assert!(
		host.events.register_chain(99, generation).is_some(),
		"a shared-bus connect was invalidated by an unrelated execution close",
	);
}

/// A close for an id neither bus registered is the real early-close case
/// and must still invalidate the execution's own in-flight connects.
#[test]
fn an_unknown_close_still_invalidates_the_executions_own_connects() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());
	let execution = open_app(&host, Arc::new(EventCallbacks::new()), "chain.dot");

	let generation = execution.events.chain_close_generation();
	execution.notify_chain_closed(404);

	assert!(
		execution.events.register_chain(404, generation).is_none(),
		"a close that beat its own connect was not reported as an early close",
	);
}

#[test]
fn native_execution_authorizes_device_permission_from_stored_decision() {
	let callbacks = Arc::new(EventCallbacks::new());
	let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());
	let execution = open_app(&host, callbacks.clone(), "motion.dot");
	let motion = truapi::latest::HostDevicePermissionRequest::Motion;
	let permission = PermissionAuthorizationRequest::Device(motion);
	let authorize = || futures::executor::block_on(execution.authorize_device_permission(motion));
	let prompts = || callbacks.device_permission_calls.load(Ordering::SeqCst);
	let undecided = (authorize().unwrap(), prompts());
	execution
		.set_permission_authorization_status(
			permission.clone(),
			PermissionAuthorizationStatus::Authorized,
		)
		.unwrap();
	let saved = (authorize().unwrap(), prompts());
	execution
		.set_permission_authorization_status(permission, PermissionAuthorizationStatus::Denied)
		.unwrap();
	let denied = (authorize().unwrap(), prompts());
	execution.shutdown();
	let closed = matches!(authorize(), Err(HostRejection::Rejected { .. }));
	assert_eq!((undecided, saved, denied, closed), ((false, 1), (true, 1), (false, 1), true));
}

#[test]
fn native_execution_shares_one_use_permissions_across_connections_only() {
	let callbacks = Arc::new(EventCallbacks {
		remote_permission_result: Ok(PermissionDecision::AllowOnce),
		..EventCallbacks::new()
	});
	let host = native_host_runtime(callbacks.clone(), native_host_runtime_config());
	let open = || open_app(&host, callbacks.clone(), "fetch.dot");
	let execution = open();
	let other = open();
	futures::executor::block_on(async {
		let admin = execution.admin();
		let request = truapi::latest::RemotePermissionRequest {
			permission: truapi::latest::RemotePermission::Remote {
				domains: vec!["api.example.com".to_string()],
			},
		};
		let context = truapi::CallContext::default();
		let sdk_request = || {
			admin
				.product_runtime()
				.request_remote_permission(&context, request.clone().into())
		};
		let granted = sdk_request().await.unwrap().into_latest();
		let permission = PermissionAuthorizationRequest::Remote(request.clone());
		let other_status = other.permission_authorization_status(permission.clone()).await.unwrap();
		let consumed = execution.authorize_remote_permission(request.clone()).await.unwrap();
		let after_use =
			execution.permission_authorization_status(permission.clone()).await.unwrap();
		let prompts_after_use = callbacks.remote_permission_calls.load(Ordering::SeqCst);
		let next_operation = execution.authorize_remote_permission(request.clone()).await.unwrap();
		let other_operation = other.authorize_remote_permission(request.clone()).await.unwrap();
		let prompts_after_operations = callbacks.remote_permission_calls.load(Ordering::SeqCst);
		sdk_request().await.unwrap();
		execution.shutdown();
		let after_shutdown = admin.permission_authorization_status(permission).await.unwrap();
		assert_eq!(
			(
				granted,
				other_status,
				consumed,
				after_use,
				prompts_after_use,
				next_operation,
				other_operation,
				prompts_after_operations,
				after_shutdown
			),
			(
				truapi::latest::RemotePermissionResponse { granted: true },
				PermissionAuthorizationStatus::NotDetermined,
				true,
				PermissionAuthorizationStatus::NotDetermined,
				1,
				true,
				true,
				3,
				PermissionAuthorizationStatus::NotDetermined,
			)
		);
	});
}

#[test]
fn the_runtime_opens_the_core_database_at_startup() {
	// Durable work resumes as soon as the runtime exists, so the database
	// has to be open before the first call reaches it.
	let dir = tempfile::tempdir().unwrap();
	let host = native_host_runtime(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			database_directory: dir.path().to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	);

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

	let _host = native_host_runtime(
		callbacks.clone(),
		HostRuntimeConfig {
			database_directory: dir.path().to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	);

	crate::test_support::wait_until(
		|| *callbacks.durable_work.lock().unwrap() == vec![true],
		"the host is told durable work is pending",
	);
}

#[test]
fn durable_recovery_returns_once_nothing_is_live() {
	let host = native_host_runtime(Arc::new(EventCallbacks::new()), native_host_runtime_config());

	assert!(futures::executor::block_on(host.run_durable_recovery()).is_ok());
}

#[test]
fn runtime_creation_retries_a_failed_database_open_with_the_same_remote_config() {
	let dir = tempfile::tempdir().unwrap();
	let missing = dir.path().join("absent");
	let remote_config = materials_remote_config_store();
	let config = HostRuntimeConfig {
		database_directory: missing.to_string_lossy().into_owned(),
		..native_host_runtime_config()
	};
	let start = || {
		NativeTrUApiHostRuntime::with_runtime_config(
			Arc::new(EventCallbacks::new()),
			config.clone(),
			remote_config.clone(),
			no_workers(),
		)
	};
	let Err(NativeRuntimeConfigError::DatabaseUnavailable { reason }) = start().map(drop) else {
		panic!("a runtime started without its database");
	};
	assert!(
		reason.starts_with(&config.database_directory),
		"the host reads which directory failed from the reason, which was: {reason}"
	);
	assert_eq!(
		remote_config.value(CoreRemoteConfig::MaterialsEnabled),
		CoreRemoteConfigValue::Bool(true)
	);

	std::fs::create_dir(&missing).unwrap();
	start().expect("the next boot reopens the database without recreating Remote Config");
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
		let host = native_host_runtime(callbacks.clone(), config);
		let callbacks = || ExecutionCallbacks { host: callbacks.clone(), chat: None, game: None };
		let product = ProductId::for_test(product_id);
		let app = host.open_app_execution(product.clone(), callbacks()).map(drop);
		let widget = host.open_widget_execution(product, callbacks()).map(drop);
		assert_eq!(widget, app, "both entry points must enforce the stack's product ID");
		app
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
	let descriptor =
		crate::test_support::test_descriptor("paseo", [0xa2; 32], [0xbb; 32], [0xcc; 32]);
	let (starts, attempts) = std::sync::mpsc::channel();
	let host = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			stack: native_bundled_stack(&descriptor, serde_json::json!({ "allowed": false })),
			..native_host_runtime_config()
		},
		CoreRemoteConfigStore::open(None),
		Arc::new(starts),
	)
	.expect("host runtime config should be valid");

	let claims = ["shared.elsewhere", "shared.dot", "shared.paseo"].map(|product| {
		let claim = host.claim_worker(ProductId::for_test(product));
		(claim.is_some(), attempts.try_iter().count())
	});

	assert_eq!(claims, [(false, 0), (false, 0), (true, 1)]);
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

/// A host runtime whose installation is `status`.
fn host_with_status(status: InstallationStatus) -> Arc<NativeTrUApiHostRuntime> {
	let config = HostRuntimeConfig { installation_status: status, ..native_host_runtime_config() };
	native_host_runtime(Arc::new(EventCallbacks::new()), config)
}

fn empty_nft_batch() -> CoreDeviceTransferBatch {
	let ledger = crate::nft::TransferredLedger { purses: vec![], handoffs: vec![] };
	CoreDeviceTransferBatch::Nft(crate::nft_purse::DeviceTransferNftBatch {
		ledger,
		cheques: vec![],
	})
}

/// Unless a phone is handing over, its purses can still change. An export would
/// miss the later changes.
#[test]
fn core_data_is_exported_only_while_handing_over() {
	let inactive = InstallationStatus::Inactive { active: None };
	let host = host_with_status(InstallationStatus::Unknown);
	let export = || {
		futures::executor::block_on(
			host.export_device_transfer_data(CoreDeviceTransferEntityKey::Nft),
		)
	};

	assert!(export().is_err());
	for status in [InstallationStatus::Active, inactive] {
		host.notify_installation_status_changed(status);
		assert!(export().is_err());
	}
	host.notify_installation_status_changed(InstallationStatus::HandingOver);
	let CoreDeviceTransferBatch::Nft(batch) = export().expect("a phone that hands over exports");
	let purses: Vec<PurseId> = batch.ledger.purses.iter().map(|purse| purse.record.id).collect();
	assert_eq!(purses, [PurseId::MAIN]);
}

/// On an active phone, products use the purses. Received data must not change
/// them at that time.
#[test]
fn core_data_is_not_applied_on_a_phone_that_is_active_or_handing_over() {
	let host = host_with_status(InstallationStatus::Active);
	let apply = || futures::executor::block_on(host.apply_device_transfer_data(empty_nft_batch()));

	let while_active = apply();
	host.notify_installation_status_changed(InstallationStatus::HandingOver);
	let while_handing_over = apply();
	host.notify_installation_status_changed(InstallationStatus::Inactive { active: None });
	let while_inactive = apply();

	assert!(while_active.is_err());
	assert!(while_handing_over.is_err());
	assert!(while_inactive.is_ok());
}

/// Whether no other connection to the database at `path` is open. SQLite turns
/// off write-ahead logging only when no other connection is open.
fn is_unused_database(path: &std::path::Path) -> bool {
	let connection = rusqlite::Connection::open(path).unwrap();
	let journal_mode: Result<String, _> =
		connection.pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0));
	journal_mode.is_ok_and(|mode| mode == "delete")
}

/// A transfer screen creates its own runtime and releases it before the app
/// creates the next one. Two cores must never use one database at once.
#[test]
fn releasing_a_signed_in_runtime_closes_its_database() {
	let dir = tempfile::tempdir().unwrap();
	let host = native_host_runtime(
		Arc::new(EventCallbacks::new()),
		HostRuntimeConfig {
			database_directory: dir.path().to_string_lossy().into_owned(),
			..native_host_runtime_config()
		},
	);
	let database = dir.path().join(crate::store::CORE_DB_FILE);
	assert!(!is_unused_database(&database), "the runtime keeps its database open");

	drop(host);

	crate::test_support::wait_until(|| is_unused_database(&database), "the database is closed");
}
