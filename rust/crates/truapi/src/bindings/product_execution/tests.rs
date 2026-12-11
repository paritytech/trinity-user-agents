use super::*;

use crate::{
	bindings::tests::*,
	platform::{
		ExecutableKind, PermissionAuthorizationRequest, PermissionAuthorizationStatus,
		PermissionDecision,
	},
};
use futures::stream::StreamExt;
use std::sync::atomic::Ordering;
use truapi::{v01, versioned::IntoLatest};

#[test]
fn a_worker_write_reaches_a_storage_subscription_in_the_products_other_execution() {
	let callbacks = Arc::new(EventCallbacks::new());
	let mut config = native_host_runtime_config();
	config.local_session_secret = None;
	config.local_session_lite_username = None;
	let host = TestHost::with_runtime_config(callbacks.clone(), config)
		.expect("host runtime config should be valid");
	let screen = host
		.open_product_execution(
			callbacks.clone(),
			None,
			None,
			native_execution_config("myapp.dot", ExecutableKind::App),
		)
		.expect("open app execution");
	let worker = host
		.open_product_execution(
			callbacks.clone(),
			None,
			None,
			native_execution_config("myapp.dot", ExecutableKind::Worker),
		)
		.expect("open worker execution");

	let key = "myapp.dot/progress".to_string();
	let mut subscription = screen.adapters.platform.subscribe_storage(key.clone());
	assert_eq!(
		futures::executor::block_on(futures::StreamExt::next(&mut subscription)),
		Some(Ok(v01::HostLocalStorageChangeItem { value: None })),
		"a subscription opens on the key's current value"
	);

	futures::executor::block_on(worker.adapters.platform.write(key, vec![9])).expect("write");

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
	let host = TestHost::with_runtime_config(callbacks.clone(), config)
		.expect("host runtime config should be valid");
	let execution = host
		.open_product_execution(
			callbacks.clone(),
			None,
			None,
			native_execution_config("myapp.dot", ExecutableKind::App),
		)
		.expect("open app execution");

	let key = "myapp.dot/progress".to_string();
	let mut subscription = execution.adapters.platform.subscribe_storage(key.clone());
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

/// The runtime installs its own observer, so a host cannot be left with a
/// pairing nobody forwards.
#[test]
fn process_runtime_shares_authority_and_replaces_one_chat_execution_per_product() {
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let app = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("shared.dot", ExecutableKind::App),
		)
		.expect("App execution should open");
	let chat_host = Arc::new(EventCallbacks::new());
	let chat = host
		.open_product_execution(
			chat_host.clone(),
			Some(chat_host.clone()),
			None,
			native_execution_config("shared.dot", ExecutableKind::Worker),
		)
		.expect("Chat execution should open");

	assert!(Arc::ptr_eq(
		app.admin.product_runtime().connection().services(),
		chat.admin.product_runtime().connection().services()
	));
	std::assert_matches!(
		app.publish_chat_action(text_chat_action("denied")),
		Err(crate::ProductRuntimeError::Denied)
	);
	chat.publish_chat_action(text_chat_action("buffered"))
		.expect("Chat action should buffer before connection");

	let replacement = host
		.open_product_execution(
			chat_host.clone(),
			Some(chat_host.clone()),
			None,
			native_execution_config("shared.dot", ExecutableKind::Worker),
		)
		.expect("replacement Chat execution should open");
	std::assert_matches!(
		chat.publish_chat_action(text_chat_action("closed")),
		Err(crate::ProductRuntimeError::Closed)
	);
	assert!(!replacement.is_closed());
	replacement
		.publish_chat_action(text_chat_action("fresh"))
		.expect("replacement execution has a fresh buffer");
}

#[test]
fn a_renderer_action_reaches_the_product_that_rendered_it() {
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("chat.dot", ExecutableKind::Worker),
		)
		.expect("Worker execution should open");

	let admin = &execution.admin;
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

struct Updates(std::sync::Mutex<Vec<crate::ResolvedMaterials>>);

impl crate::NativeMaterialsObserver for Updates {
	fn on_resolved(&self, materials: crate::ResolvedMaterials) {
		self.0.lock().unwrap().push(materials);
	}
}

fn materials_host() -> Arc<TestHost> {
	let mut config = native_host_runtime_config();
	config.materials_enabled = true;
	TestHost::with_runtime_config(Arc::new(EventCallbacks::new()), config)
		.expect("host runtime config should be valid")
}

/// A material node that falls back in a body a product rendered is the
/// product's to hear about: the resolution on its execution reports it through the
/// product's failure stream. A report is not one of the user's taps.
#[test]
fn a_material_node_that_falls_back_reaches_the_product_that_rendered_it() {
	let host = materials_host();
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("cards.dot", ExecutableKind::Worker),
		)
		.expect("Worker execution should open");
	let admin = &execution.admin;
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::with_request_id("failures-1".to_string()),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));
	let context = truapi::latest::RenderContext::PocketCard { card_id: "stamps".to_string() };
	let over_the_layer_limit = (0..17)
		.map(|_| truapi::latest::MaterialInstance { material: [7; 32], args: Vec::new() })
		.collect();
	let tree = truapi::latest::RendererNode::Materials {
		props: truapi::latest::MaterialsProps { layers: over_the_layer_limit },
		children: Vec::new(),
	};

	let updates = Box::new(Updates(std::sync::Mutex::new(Vec::new())));
	let _resolution = execution.resolve_materials(tree, context.clone(), true, updates);
	let delivered = crate::test_support::next(&mut failures)
		.expect("a failure report")
		.expect("a failure item")
		.into_latest();

	assert_eq!(
		delivered,
		truapi::latest::HostRendererFailureSubscribeItem {
			context,
			node: 0,
			material: None,
			reason: truapi::latest::MaterialFailure::LimitExceeded,
		}
	);
	assert!(!admin.product_runtime().connection().recently_tapped());
}

/// A shut execution's products hear of no more failures.
#[test]
fn shutting_an_execution_down_closes_its_failure_stream() {
	let host = materials_host();
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("cards.dot", ExecutableKind::Worker),
		)
		.expect("Worker execution should open");
	let admin = &execution.admin;

	execution.dispose().expect("execution disposal succeeds");
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		admin.product_runtime().as_ref(),
		&truapi::CallContext::with_request_id("failures-2".to_string()),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));

	std::assert_matches!(crate::test_support::next(&mut failures), Some(Err(_)));
}

#[test]
fn an_expanded_card_request_reaches_only_the_execution_that_made_it() {
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let open_widget = |product_id: &str| {
		let callbacks = Arc::new(EventCallbacks::new());
		let execution = host
			.open_product_execution(
				callbacks.clone(),
				None,
				None,
				native_execution_config(product_id, ExecutableKind::Widget),
			)
			.expect("Widget execution should open");
		(execution, callbacks)
	};
	let (card, card_callbacks) = open_widget("card.dot");
	let (_other, other_callbacks) = open_widget("other.dot");

	let admin = &card.admin;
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
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("chain.dot", ExecutableKind::App),
		)
		.expect("App execution should open");
	let mut shared_responses = execution.shared_events.register_chain(41, 0).unwrap();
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
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("chain.dot", ExecutableKind::App),
		)
		.expect("App execution should open");

	// A connect on the shared bus reads the generation, then an unrelated
	// execution connection closes while it is still in flight.
	let generation = execution.shared_events.chain_close_generation();
	let _scoped = execution.events.register_chain(7, 0).expect("scoped registration");
	execution.notify_chain_closed(7);

	assert_eq!(
		execution.shared_events.chain_close_generation(),
		generation,
		"an execution's close bumped the shared bus generation",
	);
	assert!(
		execution.shared_events.register_chain(99, generation).is_some(),
		"a shared-bus connect was invalidated by an unrelated execution close",
	);
}

/// A close for an id neither bus registered is the real early-close case
/// and must still invalidate the execution's own in-flight connects.
#[test]
fn an_unknown_close_still_invalidates_the_executions_own_connects() {
	let host = TestHost::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
	)
	.expect("host runtime config should be valid");
	let execution = host
		.open_product_execution(
			Arc::new(EventCallbacks::new()),
			None,
			None,
			native_execution_config("chain.dot", ExecutableKind::App),
		)
		.expect("App execution should open");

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
	let host =
		TestHost::with_runtime_config(callbacks.clone(), native_host_runtime_config()).unwrap();
	let execution = host
		.open_product_execution(
			callbacks.clone(),
			None,
			None,
			native_execution_config("motion.dot", ExecutableKind::App),
		)
		.unwrap();
	let motion = truapi::latest::HostDevicePermissionRequest::Motion;
	let permission = PermissionAuthorizationRequest::Device(motion);
	let authorize = || futures::executor::block_on(execution.authorize_device_permission(motion));
	let prompts = || callbacks.device_permission_calls.load(Ordering::SeqCst);
	let undecided = (authorize().unwrap(), prompts());
	futures::executor::block_on(execution.set_permission_authorization_status(
		permission.clone(),
		PermissionAuthorizationStatus::Authorized,
	))
	.unwrap();
	let saved = (authorize().unwrap(), prompts());
	futures::executor::block_on(
		execution
			.set_permission_authorization_status(permission, PermissionAuthorizationStatus::Denied),
	)
	.unwrap();
	let denied = (authorize().unwrap(), prompts());
	execution.dispose().expect("execution disposal succeeds");
	let closed = matches!(authorize(), Err(HostRejection::Rejected { .. }));
	assert_eq!((undecided, saved, denied, closed), ((false, 1), (true, 1), (false, 1), true));
}

#[test]
fn native_execution_shares_one_use_permissions_across_connections_only() {
	let callbacks = Arc::new(EventCallbacks {
		remote_permission_result: Ok(PermissionDecision::AllowOnce),
		..EventCallbacks::new()
	});
	let host =
		TestHost::with_runtime_config(callbacks.clone(), native_host_runtime_config()).unwrap();
	let open = || {
		host.open_product_execution(
			callbacks.clone(),
			None,
			None,
			native_execution_config("fetch.dot", ExecutableKind::App),
		)
		.unwrap()
	};
	let execution = open();
	let other = open();
	futures::executor::block_on(async {
		let admin = &execution.admin;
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
		execution.dispose().expect("execution disposal succeeds");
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
