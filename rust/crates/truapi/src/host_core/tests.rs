use super::*;
use crate::{
	frame::{Payload, ProtocolMessage, request_ids, subscription_ids},
	host_internal::sso_messages::{
		RemoteMessage, RemoteMessageData, decode_incoming_sso_request, v1,
	},
	host_logic::{
		root_entropy::RootEntropy,
		sso::pairing::{PairingBootstrap, establish_sso_session_info},
		statement_store::SUBMIT_STATEMENT_METHOD,
		x25519_seal::X25519PrivateKey,
	},
	test_support::{StubPlatform, runtime_config, wait_until},
};
use futures::FutureExt;
use parity_scale_codec::Encode;
use std::sync::atomic::Ordering;
use truapi::{
	CallContext,
	latest::{RemotePermission, RemotePermissionRequest, RemotePermissionResponse},
	versioned::permissions,
};

#[derive(Default)]
struct RecordingSink {
	frames: Mutex<Vec<Vec<u8>>>,
}

impl FrameSink for RecordingSink {
	fn emit_frame(&self, frame: Vec<u8>) {
		self.frames.lock().expect("recording sink mutex poisoned").push(frame);
	}
}

fn activated_signing_runtime(platform: Arc<StubPlatform>) -> HostRuntime<SigningHost> {
	use crate::platform::{HostInfo, PlatformInfo, SigningHostConfig};

	let config = SigningHostConfig::new(
		HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		PlatformInfo::default(),
		crate::test_support::test_stack("testnet", [0; 32], [0xbb; 32], [0xcc; 32]),
	)
	.expect("signing host config is valid");
	let runtime = HostRuntime::<SigningHost>::new(platform, config, Spawner::for_test());
	futures::executor::block_on(runtime.activate_local_session(RootEntropy::new([0xab; 32])))
		.expect("activation succeeds");
	runtime
}

/// An answer changed in settings applies at once: a product that was allowed
/// once is asked again after the user resets its account access.
#[test]
fn a_settings_change_to_account_access_ends_allow_once() {
	use crate::platform::{PermissionAuthorizationRequest, PermissionDecision};

	let platform = Arc::new(StubPlatform {
		permission_confirmation_decisions: std::sync::Mutex::new(
			[PermissionDecision::AllowOnce, PermissionDecision::Deny].into(),
		),
		..StubPlatform::default()
	});
	let runtime = activated_signing_runtime(platform.clone());
	let (requester, target) =
		(ProductId::for_test("myapp.testnet"), ProductId::for_test("peopl.testnet"));
	let access = || {
		futures::executor::block_on(runtime.role.accounts().consent().account_access(
			&requester,
			&target,
			platform.as_ref(),
		))
		.expect("the stub answers every prompt")
	};

	let allowed_once = access();
	futures::executor::block_on(runtime.set_permission_authorization_status(
		&requester,
		PermissionAuthorizationRequest::AccountAccess { target_product_id: target.clone() },
		PermissionAuthorizationStatus::NotDetermined,
	))
	.expect("the reset is stored");

	assert_eq!(
		(allowed_once, access(), platform.account_access_reviews.lock().unwrap().len()),
		(PermissionAuthorizationStatus::Authorized, PermissionAuthorizationStatus::Denied, 2)
	);
}

/// A status under a name the stack serves under another id is one no product
/// reads: on a `testnet` stack the product `myapp.dot` names runs as
/// `myapp.testnet`. A host that set one would take that product for changed,
/// so the permission calls refuse the name, whether it is the product a
/// status belongs to or a product the request names, and say which id the
/// product has. An id the stack serves nothing under has only its record,
/// which the host can still read.
#[test]
fn a_permission_call_refuses_a_name_the_stack_serves_under_another_id() {
	use crate::platform::PermissionAuthorizationRequest;
	use truapi::latest::{NftPurseOwner, RemotePermission, RemotePermissionRequest};

	let runtime = activated_signing_runtime(Arc::new(StubPlatform::default()));
	let access = |target: &str| PermissionAuthorizationRequest::AccountAccess {
		target_product_id: ProductId::for_test(target),
	};
	let purse_of = |owner: &str| {
		PermissionAuthorizationRequest::Remote(RemotePermissionRequest {
			permission: RemotePermission::NftPurseRead {
				owner: NftPurseOwner::Product(ProductId::for_test(owner)),
			},
		})
	};
	let read = |product_id: &str, request: PermissionAuthorizationRequest| {
		futures::executor::block_on(
			runtime.permission_authorization_status(&ProductId::for_test(product_id), request),
		)
		.map_err(|error| error.reason)
	};
	let read_all = |product_id: &str, requests: Vec<PermissionAuthorizationRequest>| {
		futures::executor::block_on(
			runtime.permission_authorization_statuses(&ProductId::for_test(product_id), requests),
		)
		.map_err(|error| error.reason)
	};
	let deny = |product_id: &str, request: PermissionAuthorizationRequest| {
		futures::executor::block_on(runtime.set_permission_authorization_status(
			&ProductId::for_test(product_id),
			request,
			PermissionAuthorizationStatus::Denied,
		))
		.map_err(|error| error.reason)
	};
	let refusal = |label: &str| {
		format!(
			"the testnet stack serves no product under the id {label}.dot, which names its \
			 product {label}.testnet"
		)
	};

	assert_eq!(
		(
			deny("myapp.dot", access("peopl.testnet")),
			read("myapp.dot", access("peopl.testnet")),
			read_all("myapp.dot", vec![access("peopl.testnet")]),
			deny("myapp.testnet", access("peopl.dot")),
			read("myapp.testnet", access("peopl.dot")),
			read_all("myapp.testnet", vec![access("peopl.testnet"), access("peopl.dot")]),
			read("myapp.testnet", purse_of("stash.dot")),
			read("left.paseo", access("peopl.testnet")),
		),
		(
			Err(refusal("myapp")),
			Err(refusal("myapp")),
			Err(refusal("myapp")),
			Err(refusal("peopl")),
			Err(refusal("peopl")),
			Err(refusal("peopl")),
			Err(refusal("stash")),
			Ok(PermissionAuthorizationStatus::NotDetermined),
		)
	);
}

/// Install `session` once the boot reconcile has reported the empty
/// session store, so its clear cannot land on top of the session.
fn install_session_after_boot(
	runtime: &HostRuntime<PairingHost>,
	platform: &StubPlatform,
	session: crate::host_logic::session::SessionInfo,
) {
	wait_until(
		|| !platform.auth_states.lock().expect("auth state list mutex poisoned").is_empty(),
		"the boot reconcile did not report the empty session store",
	);
	runtime.role.session().session_state().set_session(session);
}

fn assert_send<T: Send>(_: T) {}

fn assert_send_sync<T: Send + Sync>() {}

fn network_permission(domains: &[&str]) -> RemotePermissionRequest {
	RemotePermissionRequest {
		permission: RemotePermission::Remote {
			domains: domains.iter().map(|domain| domain.to_string()).collect(),
		},
	}
}

#[test]
fn network_access_reuses_product_grants_and_prompts_only_for_new_domains() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform::default());
		let (config, _) = runtime_config("fetch.dot");
		let runtime =
			HostRuntime::<PairingHost>::new(platform.clone(), config, Spawner::for_test());
		let admin = runtime.product_admin(product_context(&ProductId::for_test("fetch.dot")));
		let cx = CallContext::default();
		let request = network_permission(&["api.example.com"]);
		let granted = admin
			.product_runtime
			.request_remote_permission(
				&cx,
				permissions::RemotePermissionRequest::V1(request.clone()),
			)
			.await
			.unwrap();
		let mut decisions = Vec::new();
		for domain in ["API.EXAMPLE.COM.", "api.example.com", "Bücher.example"] {
			decisions.push(
				admin
					.product_runtime
					.authorize_remote_permission(
						&cx,
						permissions::RemotePermissionRequest::V1(network_permission(&[domain])),
					)
					.await
					.unwrap(),
			);
		}
		let saved = admin
			.permission_authorization_status(PermissionAuthorizationRequest::Remote(
				network_permission(&["xn--bcher-kva.example"]),
			))
			.await
			.unwrap();
		let prompted = platform.remote_permission_requests.lock().unwrap().clone();
		let allowed =
			permissions::RemotePermissionResponse::V1(RemotePermissionResponse { granted: true });
		assert_eq!(
			(granted, decisions, saved, prompted),
			(
				allowed.clone(),
				vec![allowed; 3],
				PermissionAuthorizationStatus::Authorized,
				vec![request, network_permission(&["Bücher.example"])],
			)
		);
	});
}

#[test]
fn remote_authorization_frames_consume_one_use_grants() {
	use crate::platform::PermissionDecision;
	use truapi::CallError;

	futures::executor::block_on(async {
		for request_upfront in [false, true] {
			let platform = Arc::new(StubPlatform {
				remote_permission_denied: true,
				remote_permission_decisions: Mutex::new([PermissionDecision::AllowOnce].into()),
				..Default::default()
			});
			let sink = Arc::new(RecordingSink::default());
			let (config, product) = runtime_config("fetch.dot");
			let runtime = ProductRuntime::from_platform_with_config(
				platform.clone(),
				config,
				product,
				Spawner::for_test(),
				sink.clone(),
			);
			let permission = network_permission(&["api.example.com"]);
			let request = permissions::RemotePermissionRequest::V1(permission.clone()).encode();
			let response = |granted| {
				Ok::<_, CallError<permissions::RemotePermissionError>>(
					permissions::RemotePermissionResponse::V1(RemotePermissionResponse { granted }),
				)
				.encode()
			};
			let mut requests = Vec::new();
			if request_upfront {
				requests.push(("permissions_request_remote_permission", true));
			}
			requests.extend([
				("permissions_authorize_remote_permission", true),
				("permissions_authorize_remote_permission", false),
			]);
			let mut expected = Vec::new();
			for (index, (method, granted)) in requests.into_iter().enumerate() {
				let ids = crate::frame::request_ids(method).expect("known permission request");
				let mut frame = ProtocolMessage {
					request_id: format!("permission:{index}"),
					payload: Payload {
						trait_id: ids.trait_id,
						method_id: ids.method_id,
						message_type: crate::frame::MESSAGE_TYPE_REQUEST,
						value: request.clone(),
					},
				};
				runtime.receive_frame(frame.encode()).await.unwrap();
				frame.payload.message_type = crate::frame::MESSAGE_TYPE_RESPONSE;
				frame.payload.value = response(granted);
				expected.push(frame.encode());
			}
			assert_eq!(
				(
					sink.frames.lock().unwrap().clone(),
					platform.remote_permission_requests.lock().unwrap().clone(),
				),
				(expected, vec![permission.clone(), permission]),
				"request_upfront={request_upfront}",
			);
		}
	});
}

#[test]
fn network_access_honors_wildcard_precedence_revocation_and_product_isolation() {
	futures::executor::block_on(async {
		let platform =
			Arc::new(StubPlatform { remote_permission_denied: true, ..Default::default() });
		let (config, _) = runtime_config("fetch.dot");
		let runtime =
			HostRuntime::<PairingHost>::new(platform.clone(), config, Spawner::for_test());
		let admin = runtime.product_admin(product_context(&ProductId::for_test("fetch.dot")));
		let cx = CallContext::default();
		admin
			.set_permission_authorization_status(
				PermissionAuthorizationRequest::Remote(network_permission(&["*.example.com"])),
				PermissionAuthorizationStatus::Authorized,
			)
			.await
			.unwrap();
		let mut decisions = Vec::new();
		for domain in ["api.example.com", "deep.api.example.com", "example.com"] {
			decisions.push(
				admin
					.product_runtime
					.authorize_remote_permission(
						&cx,
						permissions::RemotePermissionRequest::V1(network_permission(&[domain])),
					)
					.await
					.unwrap(),
			);
		}
		admin
			.set_permission_authorization_status(
				PermissionAuthorizationRequest::Remote(network_permission(&["api.example.com"])),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		for domain in ["api.example.com", "other.example.com"] {
			decisions.push(
				admin
					.product_runtime
					.authorize_remote_permission(
						&cx,
						permissions::RemotePermissionRequest::V1(network_permission(&[domain])),
					)
					.await
					.unwrap(),
			);
		}
		let other = runtime.product_admin(product_context(&ProductId::for_test("other.dot")));
		for _ in 0..2 {
			decisions.push(
				other
					.product_runtime
					.authorize_remote_permission(
						&cx,
						permissions::RemotePermissionRequest::V1(network_permission(&[
							"other.example.com",
						])),
					)
					.await
					.unwrap(),
			);
		}
		assert_eq!(
			(decisions, platform.remote_permission_requests.lock().unwrap().clone(),),
			(
				[true, true, false, false, true, false, false]
					.map(|granted| {
						permissions::RemotePermissionResponse::V1(RemotePermissionResponse {
							granted,
						})
					})
					.to_vec(),
				vec![
					network_permission(&["example.com"]),
					network_permission(&["other.example.com"]),
				],
			)
		);
	});
}

#[test]
fn network_access_trusted_products_ignore_recorded_denials() {
	futures::executor::block_on(async {
		let platform = Arc::new(StubPlatform::default());
		let (config, _) = runtime_config("peopl.dot");
		let runtime =
			HostRuntime::<PairingHost>::new(platform.clone(), config, Spawner::for_test());
		let admin = runtime.product_admin(product_context(&ProductId::for_test("peopl.dot")));
		let cx = CallContext::default();
		let request = network_permission(&["api.example.com"]);
		let allowed = admin
			.product_runtime
			.authorize_remote_permission(
				&cx,
				permissions::RemotePermissionRequest::V1(request.clone()),
			)
			.await
			.unwrap();
		admin
			.set_permission_authorization_status(
				PermissionAuthorizationRequest::Remote(request.clone()),
				PermissionAuthorizationStatus::Denied,
			)
			.await
			.unwrap();
		let after_denial = admin
			.product_runtime
			.authorize_remote_permission(&cx, permissions::RemotePermissionRequest::V1(request))
			.await
			.unwrap();
		assert_eq!(
			(allowed, after_denial, platform.remote_permission_requests.lock().unwrap().clone(),),
			(
				permissions::RemotePermissionResponse::V1(RemotePermissionResponse {
					granted: true
				}),
				permissions::RemotePermissionResponse::V1(RemotePermissionResponse {
					granted: true
				}),
				vec![],
			)
		);
	});
}

#[test]
fn a_cached_subtree_answers_without_reaching_the_wallet() {
	let platform = Arc::new(StubPlatform::default());
	let (host_config, _) = runtime_config("myapp.dot");
	let runtime =
		HostRuntime::<PairingHost>::new(platform.clone(), host_config, Spawner::for_test());
	let session = crate::test_support::sso_session_info();
	install_session_after_boot(&runtime, &platform, session.clone());
	runtime.role.accounts().cache_product_subtree_for_test(
		&session,
		&crate::platform::ProductId::for_test("myapp.dot"),
		[9; 32],
	);

	let key = futures::executor::block_on(
		runtime.product_subtree_public_key(&ProductId::for_test("myapp.dot"), Some(1)),
	)
	.expect("a cached subtree resolves");
	assert_eq!(key, Some([9; 32]));

	// The cache comes before the wallet. A one-millisecond deadline means
	// anything that reached for the wallet here would time out instead of
	// answering, and no statement-store traffic says it did not try.
	assert!(platform.sent_rpc.lock().expect("rpc list mutex poisoned").is_empty());
}

/// Kept subtrees are stored by product id, so one can name a product the
/// stack does not serve. The host's lookup refuses that product rather than
/// answering from the kept key.
#[test]
fn a_kept_subtree_of_an_unserved_product_is_not_returned() {
	let platform = Arc::new(StubPlatform::default());
	let (host_config, _) = runtime_config("myapp.dot");
	let runtime =
		HostRuntime::<PairingHost>::new(platform.clone(), host_config, Spawner::for_test());
	let session = crate::test_support::sso_session_info();
	install_session_after_boot(&runtime, &platform, session.clone());
	let unserved = ProductId::for_test("foo.testnet");
	runtime
		.role
		.accounts()
		.cache_product_subtree_for_test(&session, &unserved, [9; 32]);

	let error = futures::executor::block_on(runtime.product_subtree_public_key(&unserved, None))
		.expect_err("an unserved product has no subtree");
	assert_eq!(error.reason, "the dot stack serves no product under the id foo.testnet");
}

#[test]
fn a_timeout_bounds_the_wait_for_the_account_holder() {
	let platform = Arc::new(StubPlatform::default());
	let (host_config, _) = runtime_config("myapp.dot");
	let runtime =
		HostRuntime::<PairingHost>::new(platform.clone(), host_config, Spawner::for_test());
	install_session_after_boot(&runtime, &platform, crate::test_support::sso_session_info());

	// Nothing answers the wallet request, and wait_for_sso_remote_response exits
	// only on a peer answer, a disconnect, or the caller's token. Without
	// the timeout cancelling that token the call never returns, so this
	// test would hang rather than fail.
	let error = futures::executor::block_on(
		runtime.product_subtree_public_key(&ProductId::for_test("myapp.dot"), Some(1)),
	)
	.expect_err("an unanswered wallet request ends at its deadline");
	assert!(error.reason.contains("timed out"), "expected a timeout, got {}", error.reason);
}

#[test]
fn product_runtime_and_dispatch_future_are_send() {
	assert_send_sync::<ProductRuntime>();
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	);

	assert_send(runtime.receive_frame(Vec::new()));
}

#[derive(Default)]
struct RecordingDebugSink {
	events: Mutex<Vec<(ChannelId, FrameDirection, Vec<u8>)>>,
}

impl DebugSink for RecordingDebugSink {
	fn emit(&self, event: DebugEvent) {
		match event {
			DebugEvent::Frame { channel_id, dir, bytes } => self
				.events
				.lock()
				.expect("debug events mutex poisoned")
				.push((channel_id, dir, bytes)),
		}
	}
}

#[test]
fn debug_sink_taps_frames_in_both_directions() {
	let platform = Arc::new(StubPlatform::default());
	let sink = Arc::new(RecordingSink::default());
	let debug = Arc::new(RecordingDebugSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		sink.clone(),
	);
	runtime.set_debug_sink(ChannelId("myapp.dot".to_string()), debug.clone());

	let ids = subscription_ids("theme_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: "theme:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::theme::HostThemeSubscribeRequest::V1.encode(),
		},
	};
	let raw = frame.encode();
	futures::executor::block_on(runtime.receive_frame(raw.clone())).unwrap();

	// The subscription's first item is emitted asynchronously; wait for it,
	// then let the tap (which runs right after delivery in `send`) settle.
	let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
	while sink.frames.lock().expect("recording sink mutex poisoned").is_empty() &&
		std::time::Instant::now() < deadline
	{
		std::thread::sleep(std::time::Duration::from_millis(5));
	}
	std::thread::sleep(std::time::Duration::from_millis(20));

	// Snapshot into owned vecs (never hold a lock across an assertion).
	let (inbound, outbound, channels): (Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<ChannelId>) = {
		let events = debug.events.lock().expect("debug events mutex poisoned");
		(
			events
				.iter()
				.filter(|(_, dir, _)| *dir == FrameDirection::In)
				.map(|(_, _, bytes)| bytes.clone())
				.collect(),
			events
				.iter()
				.filter(|(_, dir, _)| *dir == FrameDirection::Out)
				.map(|(_, _, bytes)| bytes.clone())
				.collect(),
			events.iter().map(|(cid, _, _)| cid.clone()).collect(),
		)
	};
	let delivered = sink.frames.lock().expect("recording sink mutex poisoned").clone();

	// Every event carries the installed channel id.
	assert!(
		channels.iter().all(|c| *c == ChannelId("myapp.dot".to_string())),
		"every event carries its channel id"
	);
	// Inbound tapped once, untouched, before decode.
	assert_eq!(inbound, vec![raw], "inbound frame tapped exactly once, untouched");
	// Both directions fire, and every delivered outbound frame is tapped in
	// order: the tap is in the path, not a fabricated side channel.
	assert!(!outbound.is_empty(), "at least one outbound frame is tapped");
	assert_eq!(outbound, delivered, "every delivered outbound frame is tapped, in order");
}

/// A sink whose `Drop` panics. `emit` is a no-op: the point is the destructor,
/// which `set_debug_sink` runs when it replaces this sink.
struct PanicOnDropSink;

impl DebugSink for PanicOnDropSink {
	fn emit(&self, _event: DebugEvent) {}
}

impl Drop for PanicOnDropSink {
	fn drop(&mut self) {
		panic!("out-of-repo sink destructor");
	}
}

/// Records how many frames the transport had already delivered at the moment
/// each outbound tap fired, which is what pins the deliver-THEN-tap ordering.
struct DeliveryOrderSink {
	transport: Arc<RecordingSink>,
	delivered_at_tap: Mutex<Vec<usize>>,
}

impl DebugSink for DeliveryOrderSink {
	fn emit(&self, event: DebugEvent) {
		let DebugEvent::Frame { dir, .. } = event;
		if dir != FrameDirection::Out {
			return;
		}
		let delivered = self.transport.frames.lock().expect("recording sink mutex poisoned").len();
		self.delivered_at_tap
			.lock()
			.expect("delivery order mutex poisoned")
			.push(delivered);
	}
}

#[test]
fn a_panicking_sink_destructor_does_not_poison_the_tap_for_later_frames() {
	// `set_debug_sink` takes the previous sink out under the lock and drops it
	// after releasing. If it dropped in place instead, this destructor's unwind
	// would poison the debug mutex and - before the recovery below it - every
	// subsequent frame would panic on that lock, killing a live host over a
	// third-party sink's `Drop`. Both properties are asserted: the unwind
	// surfaces to whoever INSTALLS a sink, and the tap keeps working after.
	//
	// This pins the two fixes as a PAIR, not individually: reverting only the
	// drop-outside-the-guard change leaves the poison recovery to absorb it, and
	// reverting only the recovery leaves no poisoner to trip it. Restoring both
	// (the original code) fails here on the poisoned lock, which is the
	// production shape being guarded against.
	let platform = Arc::new(StubPlatform::default());
	let transport = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		transport,
	);
	let channel = ChannelId("myapp.dot".to_string());
	runtime.set_debug_sink(channel.clone(), Arc::new(PanicOnDropSink));

	// Replacing it drops the panicking sink. The unwind lands HERE, on the
	// installer, not on a later frame.
	let replaced = Arc::new(RecordingDebugSink::default());
	let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
		runtime.set_debug_sink(channel.clone(), replaced.clone());
	}));
	assert!(installed.is_err(), "the destructor's panic should surface to the installer");

	// The mutex must not be poisoned: the new sink is reachable and taps.
	let ids = subscription_ids("theme_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: "theme:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::theme::HostThemeSubscribeRequest::V1.encode(),
		},
	};
	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();
	let tapped = replaced.events.lock().expect("debug events mutex poisoned").len();
	assert!(tapped > 0, "the replacement sink should still receive frames after the panic");
}

/// The inbound tap runs BEFORE decode, so a frame the codec rejects is still
/// observed. Asserting a well-formed frame reaches the sink cannot see this -
/// it arrives either way. Only an undecodable frame can: the call must fail AND
/// the sink must still hold those exact bytes.
#[test]
fn a_corrupt_inbound_frame_is_tapped_even_though_decode_rejects_it() {
	let platform = Arc::new(StubPlatform::default());
	let transport = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		transport,
	);
	let debug = Arc::new(RecordingDebugSink::default());
	runtime.set_debug_sink(ChannelId("myapp.dot".to_string()), debug.clone());

	// Not a `ProtocolMessage`: the leading compact length claims far more
	// bytes than follow, so decode fails before any field is read.
	let corrupt = vec![0xff, 0xff, 0xff, 0xff];
	let outcome = futures::executor::block_on(runtime.receive_frame(corrupt.clone()));
	std::assert_matches!(
		outcome, Err(ProductRuntimeError::InvalidFrame { .. }),
		"expected decode to reject the frame, got {outcome:?}"
	);

	let events = debug.events.lock().expect("debug events mutex poisoned");
	assert_eq!(events.len(), 1, "a frame rejected by decode must still be tapped");
	assert_eq!(events[0].1, FrameDirection::In);
	assert_eq!(events[0].2, corrupt, "the tap must carry the original bytes, not a decoded form");
}

/// A sink whose destructor panics must not unwind the FRAME path.
///
/// `set_debug_sink` drops the previous sink outside the lock, which covers the
/// case where the installer holds the last reference. It does not cover this
/// one: the frame path clones its own `Arc` before tapping, so if the sink is
/// replaced while that tap is in flight, the frame path holds the last
/// reference and runs the destructor itself. `emit_debug` takes the clone by
/// value so that drop lands inside its `catch_unwind`; with `&dyn DebugSink`
/// the clone instead dies at the caller's scope end, outside the guard, and
/// unwinds a live dispatch.
#[test]
fn a_panicking_sink_destructor_does_not_unwind_the_frame_path() {
	/// Blocks inside `emit` until the installer has released its reference, so
	/// the frame path is provably the one that drops this sink.
	struct HandoffSink {
		tapped: std::sync::mpsc::SyncSender<()>,
		release: Mutex<std::sync::mpsc::Receiver<()>>,
	}
	impl DebugSink for HandoffSink {
		fn emit(&self, _event: DebugEvent) {
			let _ = self.tapped.send(());
			let _ = self.release.lock().expect("release receiver poisoned").recv();
		}
	}
	impl Drop for HandoffSink {
		fn drop(&mut self) {
			panic!("out-of-repo sink destructor");
		}
	}

	let platform = Arc::new(StubPlatform::default());
	let transport = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = Arc::new(ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		transport,
	));
	let channel = ChannelId("myapp.dot".to_string());

	let (tapped_tx, tapped_rx) = std::sync::mpsc::sync_channel(1);
	let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
	runtime.set_debug_sink(
		channel.clone(),
		Arc::new(HandoffSink { tapped: tapped_tx, release: Mutex::new(release_rx) }),
	);

	let ids = subscription_ids("theme_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: "theme:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::theme::HostThemeSubscribeRequest::V1.encode(),
		},
	};
	let encoded = frame.encode();
	let frame_runtime = Arc::clone(&runtime);
	let frame_thread = std::thread::spawn(move || {
		futures::executor::block_on(frame_runtime.receive_frame(encoded))
	});

	// Wait until the tap is inside `emit`, holding its own clone.
	tapped_rx
		.recv_timeout(std::time::Duration::from_secs(5))
		.expect("tap never fired");
	// Replace the sink: the installer's reference goes, leaving the frame
	// path's clone as the last one.
	runtime.set_debug_sink(channel, Arc::new(RecordingDebugSink::default()));
	let _ = release_tx.send(());

	let outcome = frame_thread.join();
	assert!(outcome.is_ok(), "a panicking sink destructor unwound the frame path");
}

#[test]
fn outbound_frames_are_delivered_before_they_are_tapped() {
	// `send` hands the frame to the transport and taps afterwards, so no sink can
	// delay or drop THIS frame - it is already delivered. It says nothing about
	// the next one: `send` returns only after the tap, so a slow sink delays
	// every subsequent frame (see `DebugSink::emit`). Asserting the two lists
	// match cannot see the ordering at all - they are order-identical either way.
	// Counting deliveries AT TAP TIME can: tap N must observe N deliveries, and
	// tapping first would make it N-1.
	let platform = Arc::new(StubPlatform::default());
	let transport = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		transport.clone(),
	);
	let debug = Arc::new(DeliveryOrderSink {
		transport: transport.clone(),
		delivered_at_tap: Mutex::new(Vec::new()),
	});
	runtime.set_debug_sink(ChannelId("myapp.dot".to_string()), debug.clone());

	let ids = subscription_ids("theme_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: "theme:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::theme::HostThemeSubscribeRequest::V1.encode(),
		},
	};
	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();

	let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
	while debug.delivered_at_tap.lock().expect("delivery order mutex poisoned").is_empty() &&
		std::time::Instant::now() < deadline
	{
		std::thread::sleep(std::time::Duration::from_millis(5));
	}
	std::thread::sleep(std::time::Duration::from_millis(20));

	let observed = debug.delivered_at_tap.lock().expect("delivery order mutex poisoned").clone();
	assert!(!observed.is_empty(), "expected at least one outbound tap");
	// Tap i (0-based) must see i+1 frames already delivered.
	let expected: Vec<usize> = (1..=observed.len()).collect();
	assert_eq!(observed, expected, "each outbound tap must run after its own frame was delivered");
}

/// Every profile that ships a host aborts on panic, so [`emit_debug`]'s
/// `catch_unwind` cannot fire in a shipping build - which is why
/// [`DebugSink::emit`] documents its no-panic rule as caller-enforced. The
/// guard still earns its keep everywhere else: `dev` inherits
/// `panic = "unwind"` (the workspace defines no `[profile.dev]`), the Makefile
/// builds `truapi-host-cli` without `--release`, and a downstream crate may
/// compile this one under its own unwinding profile.
///
/// No unit test can demonstrate the guard itself - Cargo ignores the `panic`
/// setting for test profiles, so a "the guard protected dispatch" assertion
/// passes with the guard removed. The premise is what is checkable, and this
/// fails if a shipping profile stops aborting, at which point the reasoning on
/// `DebugSink::emit` needs revisiting.
#[test]
fn shipping_profiles_abort_on_panic() {
	let workspace_manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
		.ancestors()
		.nth(3)
		.expect("crate lives at <workspace>/rust/crates/truapi")
		.join("Cargo.toml");
	let manifest = std::fs::read_to_string(&workspace_manifest)
		.expect("workspace manifest is readable from the crate directory");
	let release = manifest
		.split("[profile.release]")
		.nth(1)
		.expect("workspace defines [profile.release]")
		.split("\n[")
		.next()
		.expect("release profile section");
	assert!(
		release.contains("panic = \"abort\""),
		"release no longer aborts on panic: revisit DebugSink::emit's contract docs"
	);
	assert!(
		manifest.contains("[profile.codegen]") && manifest.contains("inherits = \"release\""),
		"codegen no longer inherits release: recheck what the native artifacts build with"
	);
}

#[test]
fn frame_direction_wire_str_is_product_vantage() {
	// The wire string is product-vantage (what the debugger and design doc
	// use), the inverse of the enum's host-vantage names: a frame the host
	// tapped as `In` (product to core) *left the product*, so it serializes
	// as `"out"`. This pins the convention so a sink can't re-invert it.
	assert_eq!(FrameDirection::In.wire_str(), "out");
	assert_eq!(FrameDirection::Out.wire_str(), "in");
}

#[test]
fn app_connection_rejects_rendering() {
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	);

	assert!(matches!(
		runtime.control().render(truapi::latest::ProductRendererRenderRequest {
			context: truapi::latest::RenderContext::ChatMessage {
				room_id: "room".into(),
				message_id: "message".into(),
				message_type: "vote".into(),
			},
			payload: vec![],
		}),
		Err(ProductRuntimeError::Denied)
	));
}

#[test]
fn worker_connection_renders_and_receives_actions_without_a_session() {
	// Renderer is gated on Worker execution alone, so a signed-out host
	// still reaches the product.
	let (host_config, _) = runtime_config("worker.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("worker.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	);
	let host = runtime.admin.product_runtime().clone();
	assert!(
		runtime.activity.core.session_state().current().is_none(),
		"the fixture must be signed out for this test to mean anything"
	);

	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		host.as_ref(),
		&CallContext::with_request_id("renderer:1".to_string()),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));

	let _render = runtime
		.control()
		.render(truapi::latest::ProductRendererRenderRequest {
			context: truapi::latest::RenderContext::PocketCard { card_id: "loyalty".into() },
			payload: vec![],
		})
		.expect("a signed-out Worker connection may render");

	let published = truapi::latest::HostRendererActionSubscribeItem {
		context: truapi::latest::RenderContext::PocketCard { card_id: "loyalty".into() },
		action_id: "vote".into(),
		payload: vec![],
	};
	runtime
		.control()
		.publish_renderer_action(published.clone())
		.expect("a signed-out Worker connection may receive actions");

	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	let delivered = match actions.poll_next_unpin(&mut cx) {
		core::task::Poll::Ready(Some(item)) => item,
		other => panic!("a published renderer action must be ready, got {other:?}"),
	};
	let Ok(delivered @ truapi::versioned::renderer::HostRendererActionSubscribeItem::V1(_)) =
		delivered
	else {
		panic!("expected a renderer action item")
	};
	assert_eq!(truapi::versioned::IntoLatest::into_latest(delivered), published);
}

struct WorkerTestTransport;

impl crate::WorkerTransport for WorkerTestTransport {
	fn close(&self) {}
}

fn handshake_worker(runtime: &ProductRuntime) {
	futures::executor::block_on(truapi::api::System::handshake(
		runtime.admin.product_runtime().as_ref(),
		&CallContext::default(),
		latest::HostHandshakeRequest { codec_version: truapi::WIRE_CODEC_VERSION }.into(),
	))
	.unwrap();
}

#[test]
fn funding_calls_follow_the_worker_socket_that_can_answer() {
	let host = activated_signing_runtime(Arc::new(StubPlatform::default()));
	let product = ProductId::for_test("ramp.testnet");
	let (send, starts) = std::sync::mpsc::channel::<Arc<crate::WorkerAttempt>>();
	assert!(host.workers().install_engine(Arc::new(send)), "the host needs a worker engine");
	let _claim = host.hold_worker(&product).unwrap();
	let attempt = starts.try_recv().unwrap();
	let execution = host
		.workers()
		.open_execution::<_, WorkerOpenError>(&attempt, |execution| {
			Ok((execution.clone(), Arc::new(WorkerTestTransport)))
		})
		.unwrap();
	assert!(attempt.module_started(), "the worker is waiting for its first socket");
	let open = || {
		host.worker_product_runtime(&execution, Arc::new(RecordingSink::default()))
			.unwrap()
	};
	let registry = host.services.funding();
	let current = || registry.connected_link_besides(&product, None).now_or_never();
	let wait_for_link = |besides: Option<&Arc<dyn FundingProviderLink>>| {
		crate::test_support::finish(
			crate::test_support::ANSWER_WAIT,
			registry.connected_link_besides(&product, besides),
		)
	};
	let first = open();
	handshake_worker(&first);
	let primary = wait_for_link(None);
	let second = open();
	assert!(
		current().is_some_and(|link| Arc::ptr_eq(&primary, &link)),
		"a socket cannot take funding calls until its handshake succeeds"
	);
	handshake_worker(&second);
	let failed = wait_for_link(Some(&primary));
	drop(second);
	let retry = wait_for_link(Some(&failed));
	assert!(Arc::ptr_eq(&primary, &retry), "a quote can retry on the surviving socket");
	drop(first);
	assert!(current().is_none(), "funding has no route after the last socket closes");
}

#[test]
fn worker_handshakes_route_calls_only_after_attachment_and_to_the_live_socket() {
	struct Engine {
		starts: std::sync::mpsc::Sender<Arc<crate::WorkerAttempt>>,
		first_start: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
	}
	impl crate::WorkerEngine for Engine {
		fn start(&self, attempt: Arc<crate::WorkerAttempt>) -> Arc<dyn crate::WorkerLaunch> {
			self.starts.send(attempt).unwrap();
			let gate = self.first_start.lock().unwrap().take();
			if let Some(gate) = gate {
				gate.recv().unwrap();
			}
			Arc::new(|| {})
		}
	}

	let new_host = || {
		let (config, _) = runtime_config("worker.dot");
		HostRuntime::<PairingHost>::new(
			Arc::new(StubPlatform::default()),
			config,
			Spawner::for_test(),
		)
	};
	let host = Arc::new(new_host());
	let (send, starts) = std::sync::mpsc::channel();
	let (resume, gate) = std::sync::mpsc::channel();
	assert!(
		host.workers()
			.install_engine(Arc::new(Engine { starts: send, first_start: Mutex::new(Some(gate)) })),
		"a manager accepts its first engine"
	);
	let product = ProductId::for_test("worker.dot");
	let start = std::thread::spawn({
		let host = host.clone();
		let product = product.clone();
		move || host.hold_worker(&product).unwrap()
	});
	let attempt = starts.recv().unwrap();
	let other = new_host();
	let new_sink = || Arc::new(RecordingSink::default());
	let connect = |execution: &Arc<crate::WorkerExecution>| {
		let sink = new_sink();
		let runtime = host.worker_product_runtime(execution, sink.clone()).unwrap();
		handshake_worker(&runtime);
		(runtime, sink)
	};
	let (execution, (first, first_sink)) = host
		.workers()
		.open_execution::<_, crate::WorkerOpenError>(&attempt, |execution| {
			assert_eq!(
				other.worker_product_runtime(execution, new_sink()).map(drop),
				Err(crate::WorkerOpenError::WrongHost)
			);
			let socket = connect(execution);
			assert!(attempt.module_started(), "a current attempt accepts its module start");
			assert_eq!(host.workers().state(&product), crate::WorkerState::Pending);
			Ok(((execution.clone(), socket), Arc::new(WorkerTestTransport)))
		})
		.unwrap();
	assert_eq!(
		host.workers().state(&product),
		crate::WorkerState::Running { execution: execution.clone() }
	);
	let (second, second_sink) = connect(&execution);
	let render = || {
		execution.render_stream(latest::ProductRendererRenderRequest {
			context: latest::RenderContext::PocketCard { card_id: "weather".into() },
			payload: vec![],
		})
	};
	let _newest = render().unwrap();
	assert!(
		first_sink.frames.lock().unwrap().is_empty(),
		"a render goes only to the newest attached socket"
	);
	assert_eq!(second_sink.frames.lock().unwrap().len(), 1);
	drop(second);
	let _remaining = render().unwrap();
	assert_eq!(first_sink.frames.lock().unwrap().len(), 1);
	first.dispose();
	assert_eq!(host.workers().state(&product), crate::WorkerState::Pending);
	std::assert_matches!(render().map(drop), Err(ProductRuntimeError::NotConnected));
	let pending = host.worker_product_runtime(&execution, new_sink()).unwrap();
	let tap = Arc::new(RecordingDebugSink::default());
	pending.set_debug_sink(ChannelId("pending".into()), tap.clone());
	let send_frame = || {
		deliver_render_frame(
			&pending,
			"old",
			crate::frame::MESSAGE_TYPE_INTERRUPT,
			crate::frame::encode_clean_interrupt(),
		)
	};
	let received = || {
		tap.events
			.lock()
			.unwrap()
			.iter()
			.filter(|(_, dir, _)| *dir == FrameDirection::In)
			.count()
	};
	send_frame();
	assert_eq!(received(), 1);
	let opening = ConnectionAdapters::from_services(&host.services);
	host.workers().reload(&product);
	assert_eq!(
		host.connect_worker(&execution, opening, new_sink()).map(drop),
		Err(crate::WorkerOpenError::Closed)
	);
	assert_eq!(
		host.worker_product_runtime(&execution, new_sink()).map(drop),
		Err(crate::WorkerOpenError::Closed)
	);
	send_frame();
	assert_eq!(
		received(),
		1,
		"the retired socket stops serving frames while start is still returning"
	);
	resume.send(()).unwrap();
	let claim = start.join().unwrap();
	assert!(
		pending.disposed.load(Ordering::Acquire),
		"even a socket that never handshook was disposed"
	);
	drop(claim);
	std::assert_matches!(render().map(drop), Err(ProductRuntimeError::Closed));
}

#[test]
fn render_lifetime_is_independent_of_the_features_worker_claim() {
	let (runtime, sink) = render_runtime();
	let services = runtime.admin.product_runtime().connection().services();
	let product = ProductId::for_test("worker.dot");
	let owner =
		crate::WorkerHold::acquire(services, &product).expect("the test stack serves the product");
	let mut render = start_render(&runtime, "loyalty");
	assert_eq!(services.workers().count(&product), 1);

	deliver_render_frame(
		&runtime,
		&render_request_id(&sink, 0),
		crate::frame::MESSAGE_TYPE_INTERRUPT,
		crate::frame::encode_clean_interrupt(),
	);
	assert_eq!(poll_render(&mut render), core::task::Poll::Ready(None));
	drop(render);
	assert_eq!(services.workers().count(&product), 1);

	let _replacement = start_render(&runtime, "loyalty");
	drop(owner);
	assert_eq!(services.workers().count(&product), 0);
}

/// A signed-out Worker runtime, which may render, and the sink holding the
/// start frames its renders send.
fn render_runtime() -> (ProductRuntime, Arc<RecordingSink>) {
	let (host_config, _) = runtime_config("worker.dot");
	let product = ProductContext::new_with_execution(
		ProductId::for_test("worker.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let sink = Arc::new(RecordingSink::default());
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		sink.clone(),
	);
	(runtime, sink)
}

#[test]
fn host_request_uses_subscription_routing() {
	let (runtime, sink) = render_runtime();
	let ids = crate::generated::wire_table::MethodIds { trait_id: 195, method_id: 14 };
	let mut request = Box::pin(runtime.host_subscriptions.request::<u32, String>(
		ids,
		vec![9],
		runtime.transport.clone(),
	));
	assert_eq!(request.as_mut().now_or_never(), None);
	let sent = sink.frames.lock().unwrap()[0].clone();
	let mut response = ProtocolMessage::decode(&mut &sent[..]).unwrap();
	response.payload.message_type = crate::frame::MESSAGE_TYPE_RECEIVE;
	response.payload.value = 7_u32.encode();
	futures::executor::block_on(runtime.receive_frame(response.encode())).unwrap();
	assert_eq!(request.as_mut().now_or_never(), Some(Ok(7)));
}

#[test]
fn disposing_the_runtime_finishes_its_host_requests() {
	let (runtime, sink) = render_runtime();
	let ids = crate::generated::wire_table::MethodIds { trait_id: 195, method_id: 14 };
	let mut request = Box::pin(runtime.host_subscriptions.request::<u32, String>(
		ids,
		vec![9],
		runtime.transport.clone(),
	));
	assert_eq!(request.as_mut().now_or_never(), None);
	runtime.dispose();
	let closed = Err(truapi::CallError::HostFailure {
		reason: "the product connection closed while the stream was open".into(),
	});
	let next =
		runtime
			.host_subscriptions
			.request::<u32, String>(ids, vec![10], runtime.transport.clone());
	assert_eq!(
		(request.as_mut().now_or_never(), next.now_or_never(), sink.frames.lock().unwrap().len()),
		(
			Some(closed),
			Some(Err(truapi::CallError::HostFailure {
				reason: "host-initiated subscriptions are closed".into(),
			})),
			1,
		),
	);
}

/// Open one render for a Pocket card.
fn start_render(
	runtime: &ProductRuntime,
	card_id: &str,
) -> truapi::Subscription<v01::RendererNode, truapi::CallError<v01::GenericError>> {
	runtime
		.control()
		.render(truapi::latest::ProductRendererRenderRequest {
			context: truapi::latest::RenderContext::PocketCard { card_id: card_id.to_string() },
			payload: vec![],
		})
		.expect("a Worker connection may render")
}

#[test]
fn only_a_footer_context_renders_in_v2() {
	// A product on the published SDK decodes only V1 render requests, and a
	// footer context exists only in V2, which the product that docked the card speaks.
	let (runtime, sink) = render_runtime();
	let footer = truapi::latest::ProductRendererRenderRequest {
		context: truapi::latest::RenderContext::ChatRoomFooter {
			room_id: "room".into(),
			message_type: "register".into(),
		},
		payload: vec![1],
	};
	let message = truapi::latest::ProductRendererRenderRequest {
		context: truapi::latest::RenderContext::ChatMessage {
			room_id: "room".into(),
			message_id: "message-1".into(),
			message_type: "vote".into(),
		},
		payload: vec![2],
	};

	// When
	let _renders = [footer.clone(), message]
		.map(|request| runtime.control().render(request).expect("a Worker connection may render"));

	// Then
	let sent: Vec<_> = sink
		.frames
		.lock()
		.expect("recording sink mutex poisoned")
		.iter()
		.map(|frame| {
			let start =
				ProtocolMessage::decode(&mut frame.as_slice()).expect("a start frame decodes");
			truapi::versioned::renderer::ProductRendererRenderRequest::decode(
				&mut start.payload.value.as_slice(),
			)
			.expect("a render request decodes")
		})
		.collect();
	assert_eq!(
		sent,
		[
			truapi::versioned::renderer::ProductRendererRenderRequest::V2(footer),
			truapi::versioned::renderer::ProductRendererRenderRequest::V1(
				v01::ProductRendererRenderRequest {
					context: v01::RenderContext::ChatMessage {
						room_id: "room".into(),
						message_id: "message-1".into(),
						message_type: "vote".into(),
					},
					payload: vec![2],
				}
			),
		]
	);
}

/// Request id of the render start frame sent at `index`.
fn render_request_id(sink: &RecordingSink, index: usize) -> String {
	let frames = sink.frames.lock().expect("recording sink mutex poisoned");
	let frame = frames.get(index).expect("the render sent a start frame");
	ProtocolMessage::decode(&mut frame.as_slice())
		.expect("a start frame decodes")
		.request_id
}

/// Deliver one product frame on the render stream `request_id` names.
fn deliver_render_frame(
	runtime: &ProductRuntime,
	request_id: &str,
	message_type: u8,
	value: Vec<u8>,
) {
	let ids = subscription_ids("renderer_render").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: request_id.to_string(),
		payload: Payload { trait_id: ids.trait_id, method_id: ids.method_id, message_type, value },
	}
	.encode();
	futures::executor::block_on(runtime.receive_frame(frame))
		.expect("the product frame is well formed");
}

/// Poll one render once with a waker that does nothing.
fn poll_render(
	render: &mut truapi::Subscription<v01::RendererNode, truapi::CallError<v01::GenericError>>,
) -> core::task::Poll<Option<Result<v01::RendererNode, truapi::CallError<v01::GenericError>>>> {
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());
	render.poll_next_unpin(&mut cx)
}

#[test]
fn only_pocket_redraws_are_recorded_on_their_side() {
	use truapi::latest::{PocketCardSide, RenderContext, RendererNode};

	struct FaceStore(Arc<Mutex<Vec<(PocketCardSide, RendererNode)>>>);
	impl PocketFaceStore for FaceStore {
		fn open_recorder(
			&self,
			_product: &ProductId,
			_card: &str,
			side: PocketCardSide,
			_spawner: &Spawner,
		) -> PocketFaceRecorder {
			let faces = self.0.clone();
			Box::new(move |tree| faces.lock().unwrap().push((side, tree.clone())))
		}
	}

	let (runtime, sink) = render_runtime();
	let faces = Arc::new(Mutex::new(Vec::new()));
	let services = runtime.admin.product_runtime().connection().services();
	assert!(
		services.install_pocket_face_store(Arc::new(FaceStore(faces.clone()))),
		"a fresh runtime must accept the test's face store"
	);

	let tree = |text: &str| RendererNode::String { text: text.into() };
	for (context, text) in [
		(RenderContext::PocketCard { card_id: "stamps".into() }, "Front"),
		(RenderContext::PocketCardBack { card_id: "stamps".into() }, "Back"),
		(RenderContext::InputWidget { candidate_id: "stamps".into() }, "Widget"),
	] {
		let index = sink.frames.lock().unwrap().len();
		let mut render = runtime
			.control()
			.render(latest::ProductRendererRenderRequest { context, payload: vec![] })
			.unwrap();
		let item = truapi::versioned::renderer::ProductRendererRenderItem::from_latest(
			tree(text),
			RENDER_REQUEST_VERSION_EVERY_PRODUCT_DECODES,
		);
		deliver_render_frame(
			&runtime,
			&render_request_id(&sink, index),
			crate::frame::MESSAGE_TYPE_RECEIVE,
			item.encode(),
		);
		assert_eq!(poll_render(&mut render), core::task::Poll::Ready(Some(Ok(tree(text)))));
	}
	assert_eq!(
		*faces.lock().unwrap(),
		[(PocketCardSide::Front, tree("Front")), (PocketCardSide::Back, tree("Back"))]
	);
}

#[test]
fn a_back_press_reaches_only_a_connection_that_drew_that_back() {
	// A product whose SDK cannot decode a back press would lose every later
	// press, so a connection gets one only for a back it has drawn.
	let (runtime, sink) = render_runtime();
	let host = runtime.admin.product_runtime().clone();
	let mut actions = futures::executor::block_on(truapi::api::Renderer::action_subscribe(
		host.as_ref(),
		&CallContext::with_request_id("renderer:1".to_string()),
		truapi::versioned::renderer::HostRendererActionSubscribeRequest::V1,
	));
	let press = |card_id: &str| truapi::latest::HostRendererActionSubscribeItem {
		context: truapi::latest::RenderContext::PocketCardBack { card_id: card_id.to_string() },
		action_id: "stamp".into(),
		payload: vec![],
	};
	let publish = |card_id: &str| {
		runtime
			.control()
			.publish_renderer_action(press(card_id))
			.expect("a Worker may publish");
	};
	let mut cx = core::task::Context::from_waker(core::task::Waker::noop());

	publish("stamps");
	assert!(actions.poll_next_unpin(&mut cx).is_pending(), "a back not yet drawn takes no press");

	let mut back = runtime
		.control()
		.render(truapi::latest::ProductRendererRenderRequest {
			context: truapi::latest::RenderContext::PocketCardBack { card_id: "stamps".into() },
			payload: vec![],
		})
		.expect("a Worker connection may render");
	let item = truapi::versioned::renderer::ProductRendererRenderItem::V1(v01::RendererNode::Nil);
	deliver_render_frame(
		&runtime,
		&render_request_id(&sink, 0),
		crate::frame::MESSAGE_TYPE_RECEIVE,
		item.encode(),
	);
	std::assert_matches!(poll_render(&mut back), core::task::Poll::Ready(Some(Ok(_))));
	publish("other");
	publish("stamps");

	let delivered = match actions.poll_next_unpin(&mut cx) {
		core::task::Poll::Ready(Some(Ok(item))) => item,
		other => panic!("the press on the drawn back must be ready, got {other:?}"),
	};
	assert_eq!(truapi::versioned::IntoLatest::into_latest(delivered), press("stamps"));
	assert!(actions.poll_next_unpin(&mut cx).is_pending(), "a back never drawn takes no press");
}

/// Every host draws the trees the core hands it, so the core refuses an
/// inline image once for all of them.
#[test]
fn a_rendered_tree_reaches_the_host_without_refused_inline_image_bytes() {
	let (runtime, sink) = render_runtime();
	let mut render = start_render(&runtime, "loyalty");
	let image = |bytes: Vec<u8>| v01::RendererNode::Image {
		modifiers: Vec::new(),
		props: v01::ImageProps { source: v01::ImageSource::Inline(bytes), fit: None },
	};

	let item =
		truapi::versioned::renderer::ProductRendererRenderItem::V1(image(b"<svg/>".to_vec()));
	deliver_render_frame(
		&runtime,
		&render_request_id(&sink, 0),
		crate::frame::MESSAGE_TYPE_RECEIVE,
		item.encode(),
	);

	std::assert_matches!(
		poll_render(&mut render),
		core::task::Poll::Ready(Some(Ok(node))) if node == image(Vec::new())
	);
}

#[test]
fn the_host_receives_the_products_render_error() {
	let (runtime, sink) = render_runtime();
	let mut render = start_render(&runtime, "loyalty");
	let error = truapi::latest::GenericError { reason: "the product stopped drawing".to_string() };
	let interrupt = truapi::CallError::Domain(
		truapi::versioned::renderer::ProductRendererRenderError::V1(error.clone()),
	);

	deliver_render_frame(
		&runtime,
		&render_request_id(&sink, 0),
		crate::frame::MESSAGE_TYPE_INTERRUPT,
		Result::<(), _>::Err(interrupt).encode(),
	);
	assert_eq!(
		poll_render(&mut render),
		core::task::Poll::Ready(Some(Err(truapi::CallError::Domain(error))))
	);
}

#[test]
fn closing_the_execution_interrupts_an_open_render() {
	let (runtime, _sink) = render_runtime();
	let mut render = start_render(&runtime, "loyalty");

	runtime.dispose();
	std::assert_matches!(poll_render(&mut render), core::task::Poll::Ready(Some(Err(_))));
}

#[test]
fn app_connection_rejects_publishing_a_renderer_action() {
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	);

	std::assert_matches!(
		runtime.control().publish_renderer_action(
			truapi::latest::HostRendererActionSubscribeItem {
				context: truapi::latest::RenderContext::PocketCard { card_id: "card".into() },
				action_id: "vote".into(),
				payload: vec![],
			}
		),
		Err(ProductRuntimeError::Denied)
	);
}

#[test]
fn app_connection_rejects_publishing_a_chat_action() {
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	);

	std::assert_matches!(
		runtime.control().publish_chat_action(v01::HostChatActionSubscribeItem {
			room_id: "support".into(),
			peer: "myapp.dot".into(),
			payload: v01::ChatActionPayload::ActionTriggered(v01::ActionTrigger {
				message_id: "message".into(),
				action_id: "vote".into(),
				payload: None,
			}),
		}),
		Err(ProductRuntimeError::Denied)
	);
}

#[test]
fn generated_filter_denies_chat_request_on_app_connection() {
	let sink = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		sink.clone(),
	);
	let ids = crate::frame::request_ids("chat_create_room").expect("known Chat request");
	let request = v01::HostChatCreateRoomRequest {
		room_id: "room".into(),
		name: "Room".into(),
		icon: String::new(),
	};
	let value = truapi::versioned::chat::HostChatCreateRoomRequest::V1(request).encode();
	let frame = ProtocolMessage {
		request_id: "chat:1".into(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_REQUEST,
			value,
		},
	};

	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();

	let frames = sink.frames.lock().unwrap();
	assert_eq!(frames.len(), 1);
	let response = ProtocolMessage::decode(&mut frames[0].as_slice()).unwrap();
	assert_eq!(response.payload.trait_id, ids.trait_id);
	assert_eq!(response.payload.method_id, ids.method_id);
	assert_eq!(response.payload.message_type, crate::frame::MESSAGE_TYPE_RESPONSE);
	let expected: Result<
		truapi::versioned::chat::HostChatCreateRoomResponse,
		truapi::CallError<truapi::versioned::chat::HostChatCreateRoomError>,
	> = Err(truapi::CallError::Denied);
	assert_eq!(response.payload.value, expected.encode());
}

#[test]
fn generated_filter_denies_chat_register_bot_on_app_connection() {
	let sink = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		sink.clone(),
	);
	let ids = crate::frame::request_ids("chat_register_bot").expect("known Chat request");
	let request = v01::HostChatRegisterBotRequest {
		bot_id: "bot".into(),
		name: "Bot".into(),
		icon: String::new(),
	};
	let value = truapi::versioned::chat::HostChatRegisterBotRequest::V1(request).encode();
	let frame = ProtocolMessage {
		request_id: "chat:bot".into(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_REQUEST,
			value,
		},
	};

	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();

	let frames = sink.frames.lock().unwrap();
	assert_eq!(frames.len(), 1);
	let response = ProtocolMessage::decode(&mut frames[0].as_slice()).unwrap();
	assert_eq!(response.payload.trait_id, ids.trait_id);
	assert_eq!(response.payload.method_id, ids.method_id);
	assert_eq!(response.payload.message_type, crate::frame::MESSAGE_TYPE_RESPONSE);
	let expected: Result<
		truapi::versioned::chat::HostChatRegisterBotResponse,
		truapi::CallError<truapi::versioned::chat::HostChatRegisterBotError>,
	> = Err(truapi::CallError::Denied);
	assert_eq!(response.payload.value, expected.encode());
}

#[test]
fn generated_filter_denies_chat_subscription_on_app_connection() {
	let sink = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		Arc::new(StubPlatform::default()),
		host_config,
		product,
		Spawner::for_test(),
		sink.clone(),
	);
	let ids = subscription_ids("chat_action_subscribe").expect("known Chat subscription");
	let frame = ProtocolMessage {
		request_id: "chat:actions".into(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::chat::HostChatActionSubscribeRequest::V1.encode(),
		},
	};

	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();

	let frames = sink.frames.lock().unwrap();
	assert_eq!(frames.len(), 1);
	let response = ProtocolMessage::decode(&mut frames[0].as_slice()).unwrap();
	assert_eq!(response.request_id, "chat:actions");
	assert_eq!(response.payload.trait_id, ids.trait_id);
	assert_eq!(response.payload.method_id, ids.method_id);
	assert_eq!(response.payload.message_type, crate::frame::MESSAGE_TYPE_INTERRUPT);
	let expected = Some(truapi::CallError::<truapi::latest::GenericError>::Denied).encode();
	assert_eq!(response.payload.value, expected);
}

// The debug tap deliberately blocks to expose the registration race reliably.
#[test]
fn a_dispatch_racing_dispose_does_not_reach_the_platform() {
	struct ParkingDebugSink {
		entered: std::sync::mpsc::SyncSender<()>,
		release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
	}

	impl DebugSink for ParkingDebugSink {
		fn emit(&self, _event: DebugEvent) {
			let _ = self.entered.try_send(());
			if let Some(release) =
				self.release.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take()
			{
				let _ = release.recv();
			}
		}
	}

	let navigations = Arc::new(Mutex::new(Vec::new()));
	let platform =
		Arc::new(StubPlatform { navigations: navigations.clone(), ..Default::default() });
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = Arc::new(ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		Arc::new(RecordingSink::default()),
	));

	let (entered_tx, entered_rx) = std::sync::mpsc::sync_channel::<()>(1);
	let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
	runtime.set_debug_sink(
		ChannelId("race".to_string()),
		Arc::new(ParkingDebugSink { entered: entered_tx, release: Mutex::new(Some(release_rx)) }),
	);

	let ids = request_ids("system_navigate_to").expect("known request method");
	let frame = ProtocolMessage {
		request_id: "nav:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_REQUEST,
			value: truapi::versioned::system::HostNavigateToRequest::V1(
				v01::HostNavigateToRequest { url: "https://example.invalid/".to_string() },
			)
			.encode(),
		},
	}
	.encode();

	let dispatching = {
		let runtime = runtime.clone();
		std::thread::spawn(move || {
			futures::executor::block_on(runtime.receive_frame(frame)).expect("receive frame");
		})
	};

	entered_rx
		.recv_timeout(std::time::Duration::from_secs(5))
		.expect("frame never reached the debug tap");
	runtime.dispose();
	let _ = release_tx.send(());
	dispatching.join().expect("dispatch thread panicked");

	assert!(
		navigations.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_empty(),
		"a dispatch that lost the race with dispose still reached the platform"
	);
}

#[test]
fn retired_worker_operation_calls_cannot_create_or_release_references() {
	use crate::frame::{
		MESSAGE_TYPE_REQUEST, MESSAGE_TYPE_RESPONSE, MESSAGE_TYPE_START, PROTOCOL_ERROR_METHOD_ID,
		PROTOCOL_ERROR_TRAIT_ID, ProtocolErrorV1, VersionedProtocolError,
	};

	let host = activated_signing_runtime(Arc::new(StubPlatform::default()));
	let product_id = ProductId::for_test("worker.testnet");
	let product = ProductContext::new_with_execution(
		product_id.clone(),
		crate::platform::ExecutableKind::Worker,
	);
	let sink = Arc::new(RecordingSink::default());
	let worker = host.product_runtime(product, sink.clone());
	let claim = host.hold_worker(&product_id).expect("the test stack serves the product");
	for (method_id, message_type, value) in [
		(0, MESSAGE_TYPE_REQUEST, (0u8, None::<String>).encode()),
		(1, MESSAGE_TYPE_REQUEST, (0u8, 1u32).encode()),
		(2, MESSAGE_TYPE_START, vec![0]),
	] {
		let request_id = format!("legacy:{method_id}");
		let frame = ProtocolMessage {
			request_id: request_id.clone(),
			payload: Payload { trait_id: 19, method_id, message_type, value },
		};
		futures::executor::block_on(worker.receive_frame(frame.encode())).unwrap();
		let response = ProtocolMessage {
			request_id,
			payload: Payload {
				trait_id: PROTOCOL_ERROR_TRAIT_ID,
				method_id: PROTOCOL_ERROR_METHOD_ID,
				message_type: MESSAGE_TYPE_RESPONSE,
				value: VersionedProtocolError::V1(ProtocolErrorV1::UnsupportedMessage {
					trait_id: 19,
					method_id,
				})
				.encode(),
			},
		};
		let reply = sink.frames.lock().unwrap().pop();
		assert_eq!(reply, Some(response.encode()));
		assert_eq!(host.workers().count(&product_id), 1);
	}
	drop(claim);
	assert_eq!(host.workers().count(&product_id), 0);
}

#[test]
fn dispose_cancels_active_subscriptions() {
	let theme_stream_dropped = Arc::new(AtomicBool::new(false));
	let platform = Arc::new(StubPlatform {
		theme_stream_pending: true,
		theme_stream_dropped: theme_stream_dropped.clone(),
		..Default::default()
	});
	let sink = Arc::new(RecordingSink::default());
	let (host_config, product) = runtime_config("myapp.dot");
	let runtime = ProductRuntime::from_platform_with_config(
		platform,
		host_config,
		product,
		Spawner::for_test(),
		sink,
	);

	let ids = subscription_ids("theme_subscribe").expect("known subscription");
	let frame = ProtocolMessage {
		request_id: "theme:1".to_string(),
		payload: Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: crate::frame::MESSAGE_TYPE_START,
			value: truapi::versioned::theme::HostThemeSubscribeRequest::V1.encode(),
		},
	};
	futures::executor::block_on(runtime.receive_frame(frame.encode())).unwrap();

	runtime.dispose();

	let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
	while !theme_stream_dropped.load(Ordering::SeqCst) {
		assert!(
			std::time::Instant::now() < deadline,
			"dispose did not drop the active theme subscription stream"
		);
		std::thread::sleep(std::time::Duration::from_millis(5));
	}
}

/// A second installer must not take over the announcement between two
/// pairings.
#[test]
fn the_device_pairing_observer_is_installed_once() {
	use crate::platform::{HostInfo, PlatformInfo, SigningHostConfig};

	struct Inert;
	impl crate::DevicePairingObserver for Inert {
		fn device_paired(&self, _device: crate::PairedSsoPeer) {}
	}

	let config = SigningHostConfig::new(
		HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		PlatformInfo::default(),
		crate::test_support::dot_test_stack(),
	)
	.expect("signing host config is valid");
	let runtime = HostRuntime::<SigningHost>::new(
		Arc::new(StubPlatform::default()),
		config,
		Spawner::for_test(),
	);

	assert!(runtime.set_device_pairing_observer(Arc::new(Inert)));
	assert!(!runtime.set_device_pairing_observer(Arc::new(Inert)));
}

/// A signing host runtime over a stub platform, with no core database.
#[cfg(not(target_arch = "wasm32"))]
fn test_signing_runtime() -> (HostRuntime<SigningHost>, Arc<StubPlatform>) {
	use crate::platform::{HostInfo, PlatformInfo, SigningHostConfig};

	let host = HostInfo {
		name: "Polkadot Mobile".to_string(),
		icon: None,
		version: None,
		platform: truapi::latest::HostPlatform::Unknown,
	};
	let genesis = ([0; 32], [0xbb; 32], [0xcc; 32]);
	let config = SigningHostConfig::new(
		host,
		PlatformInfo::default(),
		crate::test_support::test_stack("paseo", genesis.0, genesis.1, genesis.2),
	)
	.expect("signing host config is valid");
	let platform = Arc::new(StubPlatform::default());
	(HostRuntime::<SigningHost>::new(platform.clone(), config, Spawner::for_test()), platform)
}

/// Gives `runtime` Remote Config values that turn materials on, as Firebase
/// does for a host that draws them.
#[cfg(not(target_arch = "wasm32"))]
fn draw_materials(runtime: &HostRuntime<SigningHost>) {
	let remote_config = CoreRemoteConfigTable::default();
	remote_config.set_remote_values(&[crate::CoreRemoteConfigRawValue::new(
		crate::CoreRemoteConfig::MaterialsEnabled,
		"true",
	)]);
	assert!(
		runtime.set_remote_config(Arc::new(remote_config)),
		"a runtime takes its Remote Config values once"
	);
}

/// Every durable consumer shares one core database: a second installer
/// must not swap it.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_core_database_is_installed_once() {
	let (runtime, _platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());

	assert!(!runtime.set_core_db(crate::store::open_memory_core_db()));
}

/// A host that configured no database gets a clear error rather than a
/// silently missing store.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_missing_core_database_is_reported() {
	let (runtime, _platform) = test_signing_runtime();

	assert!(matches!(runtime.services.core_db(), Err(crate::store::DbError::NotConfigured)));
}

/// NFT item keys are derived under the installation, so without a
/// provider there must be no purses rather than keys under a guessed one.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn nft_purses_stay_off_without_an_installation_provider() {
	let (runtime, _platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());

	futures::executor::block_on(runtime.start_core_services());

	assert!(runtime.services.nft_purses().is_none());
}

/// A receive key whose secret the host does not keep could never open a
/// cheque, so without encrypted storage there are no purses at all.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn nft_purses_stay_off_without_encrypted_storage() {
	let (runtime, platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());
	runtime.set_installation_provider(platform);

	futures::executor::block_on(runtime.start_core_services());

	assert!(runtime.services.nft_purses().is_none());
}

/// The setters only store their inputs, so purses are served once the
/// services start and not before.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn nft_purses_are_served_once_core_services_start() {
	let (runtime, platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());
	runtime.set_installation_provider(platform);
	runtime.set_encrypted_storage(Arc::new(
		crate::encrypted_storage::MemoryEncryptedStorage::default(),
	));

	futures::executor::block_on(runtime.start_core_services());

	assert!(runtime.services.nft_purses().is_some());
}

/// Hosts drop the runtime on every session switch, so the services NFT
/// purses run on must go with it rather than keep the signer, database
/// and tracker alive.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dropping_the_runtime_releases_nft_purse_services() {
	let (runtime, platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());
	runtime.set_installation_provider(platform);
	runtime.set_encrypted_storage(Arc::new(
		crate::encrypted_storage::MemoryEncryptedStorage::default(),
	));
	futures::executor::block_on(runtime.start_core_services());
	let services = Arc::downgrade(&runtime.services);

	drop(runtime);

	assert!(services.upgrade().is_none(), "the runtime services outlived the runtime");
}

/// Durable transactions do not depend on NFT purses, so the engine runs
/// even when purses are off.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_durable_engine_starts_without_an_installation_provider() {
	let (runtime, _platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());

	futures::executor::block_on(runtime.start_core_services());

	assert!(runtime.services.durable_engine().is_some());
}

/// A product told yes sends trees the host then draws plain, so the answer has
/// to follow `materials_enabled`: no without it, and yes as soon as it turns on, since a
/// Firebase value can arrive after the runtime started. Products ask as they
/// connect, which can be before the core database opens, so the answer does
/// not wait for it.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_materials_answer_follows_materials_enabled() {
	let (runtime, _platform) = test_signing_runtime();
	let without_table = runtime.services.draws_materials(1, &[]);
	let remote_config = Arc::new(CoreRemoteConfigTable::default());
	assert!(
		runtime.set_remote_config(remote_config.clone()),
		"a runtime takes its Remote Config values once"
	);
	let off = runtime.services.draws_materials(1, &[]);

	remote_config.set_remote_values(&[crate::CoreRemoteConfigRawValue::new(
		crate::CoreRemoteConfig::MaterialsEnabled,
		"true",
	)]);

	assert_eq!(
		(without_table, off, runtime.services.draws_materials(1, &[])),
		(false, false, true)
	);
}

/// A face a product already sent must not draw on a host whose
/// `materials_enabled` is off, so the resolve reads the key itself: plain
/// while off, loading once on.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_face_resolves_only_while_materials_enabled_is_on() {
	use truapi::latest::{
		MaterialFailure, MaterialInstance, MaterialsProps, RenderContext, RendererNode,
	};
	let (runtime, _platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());
	futures::executor::block_on(runtime.start_core_services());
	let remote_config = Arc::new(CoreRemoteConfigTable::default());
	assert!(
		runtime.set_remote_config(remote_config.clone()),
		"a runtime takes its Remote Config values once"
	);
	let face = RendererNode::Materials {
		props: MaterialsProps {
			layers: vec![MaterialInstance { material: [7; 32], args: Vec::new() }],
		},
		children: Vec::new(),
	};
	let card = RenderContext::PocketCard { card_id: "card".to_string() };
	let first_update = || {
		let language = crate::ShaderLanguage::GlslEs;
		let mut resolution =
			runtime.resolve_materials(&face, &card, language, true, Box::new(|_| {}));
		crate::test_support::next(&mut resolution).expect("an update").nodes
	};

	let off = first_update();
	remote_config.set_remote_values(&[crate::CoreRemoteConfigRawValue::new(
		crate::CoreRemoteConfig::MaterialsEnabled,
		"true",
	)]);

	assert_eq!(
		(off, first_update()),
		(
			vec![crate::NodeMaterials::Plain { reason: MaterialFailure::Unsupported }],
			vec![crate::NodeMaterials::Loading]
		)
	);
}

/// The CLI resolves faces from material files, so a material kept by hand
/// draws in the first update, without Bulletin. A file the core cannot read is refused
/// with the reason a fetched one would get.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_material_kept_by_hand_draws_without_bulletin() {
	use truapi::latest::{MaterialFailure, MaterialInstance, MaterialsProps, RendererNode};
	let text = b"// @material 1\nvec4 material(vec2 uv) {\n  return texture(r_input, uv);\n}\n";
	let no_entry_point = b"// @material 1\nfloat shade(vec2 uv) {\n  return 1.0;\n}\n";
	let keep = |runtime: &HostRuntime<SigningHost>, text: &[u8]| match futures::executor::block_on(
		runtime.keep_material(text.to_vec()),
	) {
		Err(crate::KeepMaterialError::Refused(failure)) => Err(failure),
		kept => Ok(kept.expect("the database saves it")),
	};
	let (without_database, _platform) = test_signing_runtime();
	draw_materials(&without_database);
	assert_eq!(keep(&without_database, text), Err(MaterialFailure::Unsupported));

	let (runtime, _platform) = test_signing_runtime();
	runtime.set_core_db(crate::store::open_memory_core_db());
	futures::executor::block_on(runtime.start_core_services());
	assert_eq!(
		keep(&runtime, text),
		Err(MaterialFailure::Unsupported),
		"a host that draws no materials keeps none"
	);
	draw_materials(&runtime);
	let id = keep(&runtime, text).expect("a material is kept");
	assert_eq!(id, crate::host_internal::bulletin::preimage_key(text));
	assert_eq!(keep(&runtime, no_entry_point), Err(MaterialFailure::InvalidMaterial));

	let face = RendererNode::Materials {
		props: MaterialsProps { layers: vec![MaterialInstance { material: id, args: Vec::new() }] },
		children: Vec::new(),
	};
	let card = truapi::latest::RenderContext::PocketCard { card_id: "card".to_string() };
	let language = crate::ShaderLanguage::GlslEs;
	let mut resolution = runtime.resolve_materials(&face, &card, language, true, Box::new(|_| {}));
	let materials = crate::test_support::next(&mut resolution).expect("an update");
	std::assert_matches!(
		materials.nodes[..], [crate::NodeMaterials::Ready { .. }],
		"{:?}",
		materials.nodes
	);
}

/// A Rust host that resolves a body its product rendered reports what falls back
/// to that product, as a native execution does. A report is not a tap.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_resolved_body_reports_its_fallbacks_to_the_connection_that_rendered_it() {
	use truapi::{
		latest::{
			HostRendererFailureSubscribeItem, MaterialFailure, MaterialInstance, MaterialsProps,
			RenderContext, RendererNode,
		},
		versioned::IntoLatest,
	};
	let (signing, _platform) = test_signing_runtime();
	signing.set_core_db(crate::store::open_memory_core_db());
	futures::executor::block_on(signing.start_core_services());
	draw_materials(&signing);
	let product = ProductContext::new_with_execution(
		ProductId::for_test("cards.dot"),
		crate::platform::ExecutableKind::Worker,
	);
	let runtime = signing.product_runtime(product, Arc::new(RecordingSink::default()));
	let mut failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
		runtime.admin.product_runtime().as_ref(),
		&truapi::CallContext::with_request_id("failures-1".to_string()),
		truapi::versioned::renderer::HostRendererFailureSubscribeRequest::V1,
	));
	let over_the_layer_limit = (0..17)
		.map(|_| MaterialInstance { material: [7; 32], args: Vec::new() })
		.collect();
	let tree = RendererNode::Materials {
		props: MaterialsProps { layers: over_the_layer_limit },
		children: Vec::new(),
	};
	let context = RenderContext::PocketCard { card_id: "stamps".to_string() };

	let _resolution = runtime
		.control()
		.resolve_materials(&tree, &context, crate::ShaderLanguage::GlslEs, true)
		.expect("an open connection resolves");
	let delivered = crate::test_support::next(&mut failures)
		.expect("a failure report")
		.expect("a failure item")
		.into_latest();

	assert_eq!(
		delivered,
		HostRendererFailureSubscribeItem {
			context,
			node: 0,
			material: None,
			reason: MaterialFailure::LimitExceeded,
		}
	);
	assert!(!runtime.admin.product_runtime().connection().recently_tapped());
}

/// A material reported kept has to draw on later runs without Bulletin, so one
/// the database does not save is an error rather than an ID.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_material_the_database_does_not_save_is_not_reported_kept() {
	let text = b"// @material 1\nvec4 material(vec2 uv) {\n  return texture(r_input, uv);\n}\n";
	let (runtime, _platform) = test_signing_runtime();
	let db = crate::store::open_memory_core_db();
	runtime.set_core_db(db.clone());
	futures::executor::block_on(runtime.start_core_services());
	draw_materials(&runtime);
	futures::executor::block_on(db.write(|tx| {
		Ok(tx.execute_batch(
			"CREATE TRIGGER fail BEFORE INSERT ON material
				BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
		)?)
	}))
	.expect("trigger created");

	let kept = futures::executor::block_on(runtime.keep_material(text.to_vec()));

	std::assert_matches!(kept, Err(crate::KeepMaterialError::NotSaved(_)), "{kept:?}");
}

/// The runtime keeps one set of materials, so every renderer tree shares
/// the fetches the start-up fetch began, and a second start begins none.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn core_services_install_the_materials_once() {
	let (runtime, _platform) = test_signing_runtime();
	let db = crate::store::open_memory_core_db();
	runtime.set_core_db(db.clone());
	futures::executor::block_on(runtime.start_core_services());
	futures::executor::block_on(runtime.start_core_services());

	assert!(!runtime.services.install_materials(materials(&runtime.services, db)));
}

#[test]
fn disconnect_paired_host_submits_one_disconnected_message_to_the_selected_peer() {
	let platform = Arc::new(StubPlatform {
		rpc_responses: vec![
			r#"{"jsonrpc":"2.0","id":"truapi:1","result":{"status":"new"}}"#.to_string(),
		],
		..Default::default()
	});
	let runtime = activated_signing_runtime(platform.clone());
	let peer_encryption_secret = [0x42; 32];
	let peer = PairedSsoPeer {
		statement_account_id: [0x31; 32],
		encryption_public_key: X25519PrivateKey::from(peer_encryption_secret).public_key().0,
	};
	let entropy = RootEntropy::new([0xab; 32]);
	let identity = entropy
		.derive_identity_keypair("testnet")
		.expect("identity derivation succeeds");
	let (_, responder_encryption_public_key) = entropy.derive_x25519_keypair(b"sso");
	let pairing_session = establish_sso_session_info(
		&PairingBootstrap {
			deeplink: String::new(),
			topic: [0; 32],
			statement_store_public_key: peer.statement_account_id,
			statement_store_secret: [0; 64],
			encryption_public_key: peer.encryption_public_key,
			encryption_secret_key: peer_encryption_secret,
		},
		identity.public.to_bytes(),
		responder_encryption_public_key,
	)
	.expect("pairing session derivation succeeds");
	futures::executor::block_on(runtime.disconnect_paired_host(peer))
		.expect("disconnect submission succeeds");

	let submits = platform
		.sent_rpc
		.lock()
		.expect("rpc list mutex poisoned")
		.iter()
		.filter_map(|request| {
			let value: serde_json::Value = serde_json::from_str(request).ok()?;
			(value["method"] == SUBMIT_STATEMENT_METHOD).then_some(value)
		})
		.collect::<Vec<_>>();
	let [submit] = submits.as_slice() else {
		panic!("expected one disconnect submission, got {submits:?}");
	};
	let statement_hex =
		submit["params"][0].as_str().expect("statement submit carries encoded bytes");
	let statement = hex::decode(statement_hex.strip_prefix("0x").unwrap_or(statement_hex))
		.expect("submitted statement is hex");
	let incoming = decode_incoming_sso_request(&pairing_session, &statement)
		.expect("selected peer decrypts the statement")
		.expect("submitted statement is an SSO request");
	assert_eq!(
		incoming.messages,
		vec![RemoteMessage {
			message_id: incoming.request_id,
			data: RemoteMessageData::V1(v1::RemoteMessage::Disconnected),
		}],
	);
}

#[test]
fn disconnect_paired_host_propagates_submission_failure() {
	let platform = Arc::new(StubPlatform {
        rpc_responses: vec![
            r#"{"jsonrpc":"2.0","id":"truapi:1","result":{"reason":"badProof","status":"rejected"}}"#
                .to_string(),
        ],
        ..Default::default()
    });
	let runtime = activated_signing_runtime(platform);
	let peer = PairedSsoPeer {
		statement_account_id: [0x31; 32],
		encryption_public_key: X25519PrivateKey::from([0x42; 32]).public_key().0,
	};

	let error = futures::executor::block_on(runtime.disconnect_paired_host(peer))
		.expect_err("disconnect submission failure is returned to the caller");

	assert_eq!(
		error.reason,
		r#"statement_submit not accepted: {"reason":"badProof","status":"rejected"}"#
	);
}

/// Signing-host config carrying `asset_hub`, otherwise the shape every
/// other signing test here uses.
fn signing_config_with_asset_hub(asset_hub: [u8; 32]) -> crate::platform::SigningHostConfig {
	use crate::platform::{HostInfo, PlatformInfo, SigningHostConfig};

	SigningHostConfig::new(
		HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		PlatformInfo::default(),
		crate::test_support::test_stack("paseo", [0xaa; 32], [0xbb; 32], asset_hub),
	)
	.expect("signing host config is valid")
}

#[test]
fn a_signing_host_runtime_carries_its_asset_hub_for_manifest_resolution() {
	// Without this the signing role resolves no manifest and refuses every
	// uncached grant. A seeded cache entry is served before the hash is
	// consulted, which is why a seeded CLI looked healthy.
	let runtime = HostRuntime::<SigningHost>::new(
		Arc::new(StubPlatform::default()),
		signing_config_with_asset_hub([0xcc; 32]),
		Spawner::for_test(),
	);
	assert_eq!(
		runtime.services.asset_hub_chain_genesis_hash(),
		[0xcc; 32],
		"the signing role resolves manifests against the Asset Hub it was configured with"
	);
}

#[test]
fn a_pairing_host_runtime_carries_its_asset_hub_too() {
	// The sibling half of the same invariant, so #660 cannot recur one role
	// over.
	use crate::platform::{HostInfo, PairingHostConfig, PlatformInfo};

	let config = PairingHostConfig::new(
		HostInfo {
			name: "Polkadot Web".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Web,
		},
		PlatformInfo::default(),
		crate::test_support::test_stack("paseo", [0; 32], [0xbb; 32], [0xdd; 32]),
		"polkadotapp".to_string(),
	)
	.expect("pairing host config is valid");
	let runtime = HostRuntime::<PairingHost>::new(
		Arc::new(StubPlatform::default()),
		config,
		Spawner::for_test(),
	);
	assert_eq!(
		runtime.services.asset_hub_chain_genesis_hash(),
		[0xdd; 32],
		"the pairing role resolves manifests against its configured Asset Hub"
	);
}

#[test]
fn the_asset_hub_argument_reaches_the_asset_hub_slot() {
	// Three adjacent `[u8; 32]` by position: a transposition compiles.
	// People and Bulletin are not readable back, so pin the one slot that
	// is.
	let services = crate::runtime::services::RuntimeServices::new(
		Arc::new(StubPlatform::default()),
		crate::platform::HostInfo {
			name: "Polkadot Mobile".to_string(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Unknown,
		},
		crate::test_support::test_stack("paseo", [0xaa; 32], [0xbb; 32], [0xcc; 32]),
		Spawner::for_test(),
	);
	assert_eq!(
		services.asset_hub_chain_genesis_hash(),
		[0xcc; 32],
		"the third hash is Asset Hub, not People ([0xaa; 32]) or Bulletin ([0xbb; 32])"
	);
}

/// What a manifest lookup did: the RPC the core sent, and the genesis
/// hashes it dialled. The second is what distinguishes "asked the chain"
/// from "asked the *right* chain".
struct ManifestLookup {
	rpc: Vec<String>,
	connects: Vec<[u8; 32]>,
}

/// A cross-product storage read for `owner`, uncached, on a signing-role
/// product runtime configured with `asset_hub`.
fn signing_manifest_lookup_rpc(asset_hub: [u8; 32]) -> ManifestLookup {
	use truapi::{api::LocalStorage, versioned::local_storage::HostLocalStorageReadRequest};

	// The stub serves no dotNS, so end its responses rather than
	// wait out `dotns_lookup::OPERATION_TIMEOUT` for the same refusal.
	let platform = Arc::new(StubPlatform { chain_responses_end: true, ..StubPlatform::default() });
	let runtime = HostRuntime::<SigningHost>::new(
		platform.clone(),
		signing_config_with_asset_hub(asset_hub),
		Spawner::for_test(),
	);
	let host = ProductRuntimeHost::from_services(
		runtime.services.clone(),
		ConnectionAdapters::from_services(&runtime.services),
		runtime.role.accounts().clone(),
		runtime.role.clone(),
		ProductContext::new(ProductId::for_test("unknown.dot")),
	);
	// Nothing is cached for `wallet.dot`, so resolution reaches dotNS.
	let read = futures::executor::block_on(LocalStorage::read(
		&host,
		&truapi::CallContext::default(),
		HostLocalStorageReadRequest::V2(truapi::v02::HostLocalStorageReadRequest {
			product: Some(ProductId::for_test("wallet.dot")),
			key: "k".to_string(),
		}),
	));
	assert!(read.is_err(), "the stub serves no dotNS registry, so the read is refused");
	ManifestLookup {
		rpc: platform.sent_rpc.lock().expect("sent rpc mutex poisoned").clone(),
		connects: platform.chain_connects.lock().expect("chain connect mutex poisoned").clone(),
	}
}

#[test]
fn a_signing_host_takes_a_manifest_miss_to_the_chain() {
	// The stub refuses the read whatever the core does, so the RPC it saw is
	// what shows the core asked the chain.
	let lookup = signing_manifest_lookup_rpc([0xcc; 32]);
	assert!(!lookup.rpc.is_empty(), "a signing role resolves an uncached manifest over dotNS");

	// A lookup wired to People or Bulletin also produces RPC and also
	// refuses, so pin the chain actually dialled.
	assert_eq!(
		lookup.connects,
		vec![[0xcc; 32]],
		"the manifest lookup dials Asset Hub, not People ([0xaa; 32]) or \
         Bulletin ([0xbb; 32])"
	);
}

/// Write values for `myapp.<tld>` and for another product under `tld`: one
/// signed out, one under a wallet and one under an unscoped key. A clear can
/// then show it removed every one of the cleared product's and none of the
/// other's. The kept id starts with the cleared one, so matching on the bare
/// id would remove both.
fn seed_two_products(platform: &StubPlatform, tld: &str) -> (Vec<String>, Vec<String>) {
	use crate::platform::{ProductStorage, ProductStorageKey, ProductStorageScope};

	let stored_by = |product_id: String| {
		let product_id = ProductId::for_test(&product_id);
		let scoped = |scope| ProductStorageKey::new(product_id.clone(), scope, "theme").encode();
		vec![
			scoped(ProductStorageScope::Anonymous),
			scoped(ProductStorageScope::Account([1; 32])),
			format!("{}theme", ProductStorageKey::unscoped_owner_prefix(&product_id)),
		]
	};
	let cleared = stored_by(format!("myapp.{tld}"));
	let kept = stored_by(format!("myapp.{tld}app.{tld}"));
	futures::executor::block_on(async {
		for key in cleared.iter().chain(&kept) {
			platform.write(key.clone(), vec![1]).await.expect("seed write");
		}
	});
	(cleared, kept)
}

/// Which of `keys` the platform still holds.
fn still_stored(platform: &StubPlatform, keys: &[String]) -> Vec<bool> {
	let storage = platform.local_storage.lock().expect("local storage mutex poisoned");
	keys.iter().map(|key| storage.contains_key(key)).collect()
}

/// Forgetting a product on a pairing host takes the values it wrote with
/// its grants, so the product opened again starts from nothing.
#[test]
fn forgetting_a_product_on_a_pairing_host_clears_its_storage() {
	let platform = Arc::new(StubPlatform::default());
	let (host_config, _) = runtime_config("myapp.dot");
	let runtime =
		HostRuntime::<PairingHost>::new(platform.clone(), host_config, Spawner::for_test());
	let (cleared, kept) = seed_two_products(&platform, "dot");

	futures::executor::block_on(runtime.clear_product_state(&ProductId::for_test("myapp.dot")))
		.expect("clear product state");

	assert_eq!(
		(still_stored(&platform, &cleared), still_stored(&platform, &kept)),
		(vec![false; 3], vec![true; 3])
	);
}

/// A clear that fails part way must not leave an unscoped value behind in a
/// product it emptied, or the product's next storage call would move it
/// back. Unable to list the unscoped values, it removes nothing.
#[test]
fn a_clear_that_cannot_list_unscoped_values_removes_nothing() {
	let platform = Arc::new(StubPlatform::default());
	*platform
		.product_storage_listing_error
		.lock()
		.expect("listing error mutex poisoned") = Some("store unavailable");
	let (host_config, _) = runtime_config("myapp.dot");
	let runtime =
		HostRuntime::<PairingHost>::new(platform.clone(), host_config, Spawner::for_test());
	let (cleared, _) = seed_two_products(&platform, "dot");

	let result =
		futures::executor::block_on(runtime.clear_product_state(&ProductId::for_test("myapp.dot")));

	assert_eq!((result.is_err(), still_stored(&platform, &cleared)), (true, vec![true; 3]));
}

/// The same on a signing host, whose grants live in its local activation.
#[test]
fn forgetting_a_product_on_a_signing_host_clears_its_storage() {
	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform.clone());
	let (cleared, kept) = seed_two_products(&platform, "testnet");

	futures::executor::block_on(runtime.clear_product_state(&ProductId::for_test("myapp.testnet")))
		.expect("clear product state");

	assert_eq!(
		(still_stored(&platform, &cleared), still_stored(&platform, &kept)),
		(vec![false; 3], vec![true; 3])
	);
}

/// A host administers stored state under the id it names, served or not. So
/// it can clear what was kept under a `dot` id on a stack that serves that
/// name under its own TLD, and under another network's id, and neither clear
/// touches the stack's own product of that name.
#[test]
fn a_host_clears_what_was_stored_under_an_id_the_stack_does_not_serve() {
	use crate::platform::{ProductStorage, ProductStorageKey, ProductStorageScope};

	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform.clone());
	let stored_by = |product_id: &str| {
		let product_id = ProductId::for_test(product_id);
		ProductStorageKey::new(product_id, ProductStorageScope::Anonymous, "theme").encode()
	};
	let keys = ["myapp.testnet", "myapp.dot", "left.paseo"].map(stored_by);
	futures::executor::block_on(async {
		for key in &keys {
			platform.write(key.clone(), vec![1]).await.expect("seed write");
		}
	});
	let stored = || {
		let storage = platform.local_storage.lock().expect("local storage mutex poisoned");
		keys.clone().map(|key| storage.contains_key(&key))
	};

	futures::executor::block_on(runtime.clear_product_state(&ProductId::for_test("myapp.dot")))
		.expect("clear product state");
	assert_eq!(stored(), [true, false, true]);

	futures::executor::block_on(runtime.clear_product_state(&ProductId::for_test("left.paseo")))
		.expect("clear product state");
	assert_eq!(stored(), [true, false, false]);
}

/// A getcash top-up job with `session_id`, as its worker stores it once the
/// deposit was seen.
fn getcash_top_up_jobs(session_id: &str) -> Vec<u8> {
	serde_json::json!({
		session_id: {
			"v": 2,
			"sessionId": session_id,
			"settleAmount": "2500000",
			"phase": "swap",
			"done": false,
			"createdAt": 1_700_000_000_000_u64,
			"state": { "fundsSeenAt": 1_700_000_060_000_u64 },
		}
	})
	.to_string()
	.into_bytes()
}

/// What getcash kept outside the core lands in its product storage for the
/// wallet signed in, where its worker reads it, and its job that still owes
/// the user becomes a session getcash serves. A value the wallet already
/// holds is kept, the jobs adopted are the ones storage holds, and a repeat
/// changes nothing.
#[test]
fn getcash_values_are_stored_for_the_wallet_and_its_jobs_adopted() {
	use crate::{
		host_logic::funding::getcash_jobs::TOP_UPS_KEY,
		platform::{ProductStorage, ProductStorageKey, ProductValue},
	};

	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform.clone());
	runtime.set_core_db(crate::store::open_memory_core_db());
	let getcash = ProductId::for_test("getcash.testnet");
	let scope = runtime.role.session_state().current().expect("signed in").storage_scope();
	let stored = |key: &str| {
		let key = ProductStorageKey::new(getcash.clone(), scope, key).encode();
		futures::executor::block_on(platform.read(key)).expect("read")
	};
	let values = || {
		vec![
			ProductValue { key: TOP_UPS_KEY.to_string(), value: getcash_top_up_jobs("dot:1") },
			ProductValue { key: "getsome:requests".to_string(), value: b"[1]".to_vec() },
			ProductValue { key: "getsome:probed".to_string(), value: b"[2]".to_vec() },
		]
	};
	let probed = ProductStorageKey::new(getcash.clone(), scope, "getsome:probed").encode();
	futures::executor::block_on(platform.write(probed, b"[9]".to_vec())).expect("seed write");

	let adopted = futures::executor::block_on(runtime.adopt_getcash_funding(&getcash, values()))
		.expect("adopted");
	let again = futures::executor::block_on(runtime.adopt_getcash_funding(&getcash, values()))
		.expect("adopted");

	let session = runtime.funding_session("dot:1").expect("held");
	assert_eq!(
		(
			adopted,
			again,
			stored(TOP_UPS_KEY),
			stored("getsome:requests"),
			stored("getsome:probed"),
			session.money_moved(),
			session.provider_id,
		),
		(
			vec!["dot:1".to_string()],
			Vec::new(),
			Some(getcash_top_up_jobs("dot:1")),
			Some(b"[1]".to_vec()),
			Some(b"[9]".to_vec()),
			true,
			Some(getcash),
		)
	);
}

/// The jobs adopted are the ones getcash's storage holds: jobs it already
/// keeps there for the wallet are not replaced by the ones handed over, so
/// no session is opened for a job its worker cannot find.
#[test]
fn getcash_jobs_already_in_its_storage_are_the_ones_adopted() {
	use crate::{
		host_logic::funding::getcash_jobs::TOP_UPS_KEY,
		platform::{ProductStorage, ProductStorageKey, ProductValue},
	};

	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform.clone());
	runtime.set_core_db(crate::store::open_memory_core_db());
	let getcash = ProductId::for_test("getcash.testnet");
	let scope = runtime.role.session_state().current().expect("signed in").storage_scope();
	let jobs = ProductStorageKey::new(getcash.clone(), scope, TOP_UPS_KEY).encode();
	futures::executor::block_on(platform.write(jobs, getcash_top_up_jobs("dot:held")))
		.expect("seed write");

	let adopted = futures::executor::block_on(runtime.adopt_getcash_funding(
		&getcash,
		vec![ProductValue { key: TOP_UPS_KEY.to_string(), value: getcash_top_up_jobs("dot:1") }],
	))
	.expect("adopted");

	assert_eq!(adopted, vec!["dot:held".to_string()]);
}

/// A host whose product storage accepts a write and keeps nothing has not
/// stored getcash's values, so the call fails rather than answer that
/// nothing was owed, and the host keeps its own copy.
#[test]
fn getcash_values_a_host_does_not_keep_fail_the_adoption() {
	use crate::{host_logic::funding::getcash_jobs::TOP_UPS_KEY, platform::ProductValue};

	let platform =
		Arc::new(StubPlatform { product_storage_keeps_nothing: true, ..StubPlatform::default() });
	let runtime = activated_signing_runtime(platform);
	runtime.set_core_db(crate::store::open_memory_core_db());

	let result = futures::executor::block_on(runtime.adopt_getcash_funding(
		&ProductId::for_test("getcash.testnet"),
		vec![ProductValue { key: TOP_UPS_KEY.to_string(), value: getcash_top_up_jobs("dot:1") }],
	));

	assert_eq!((result.is_err(), runtime.funding_session("dot:1").is_none()), (true, true));
}

/// What the host recorded for getcash becomes its history: a top-up for what
/// it credited, a payment for what left the balance, and either as failed
/// when nothing moved. The payment sent to the key of a withdrawal the core
/// holds as a session is that session's, so it is left out and the session
/// stands for it. A repeat changes nothing, and nobody signed in is refused.
#[test]
fn what_the_host_recorded_for_getcash_becomes_its_history() {
	use crate::{
		host_logic::funding::{
			FundingStage,
			getcash_jobs::{SettledPayment, SettledTopUp, WITHDRAWALS_KEY},
		},
		platform::ProductValue,
	};

	const CREATED: u64 = 1_700_000_000_000;
	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform);
	runtime.set_core_db(crate::store::open_memory_core_db());
	let getcash = ProductId::for_test("getcash.testnet");
	let withdrawals = serde_json::json!({
		"usdt:1": {
			"v": 1,
			"sessionId": "usdt:1",
			"amount": "4000000",
			"phase": "await-rail",
			"createdAt": CREATED,
			"keyPublicKeyHex": format!("0x{}", "11".repeat(32)),
			"state": { "fundsSeenAt": CREATED + 60_000 },
		},
		"wd:meld-bank:2": {
			"v": 1,
			"sessionId": "wd:meld-bank:2",
			"amount": "4000000",
			"phase": "done",
			"done": true,
			"createdAt": CREATED,
			"keyPublicKeyHex": format!("0x{}", "22".repeat(32)),
		}
	})
	.to_string()
	.into_bytes();
	let sale = serde_json::json!({
		"sale": { "fiat": "EUR", "quotedPayout": "3.40", "fundingRequestId": "mfr-2" },
	})
	.to_string()
	.into_bytes();
	futures::executor::block_on(runtime.adopt_getcash_funding(
		&getcash,
		vec![
			ProductValue { key: WITHDRAWALS_KEY.to_string(), value: withdrawals },
			ProductValue { key: "getsome:request:wd:meld-bank:2".to_string(), value: sale },
		],
	))
	.expect("adopted");
	let top_ups = || {
		vec![
			SettledTopUp {
				id: "0a".repeat(32),
				amount: 2_500_000,
				started_at_ms: CREATED,
				credited: 2_400_000,
			},
			SettledTopUp { id: "0b".repeat(32), amount: 100, started_at_ms: CREATED, credited: 0 },
		]
	};
	let payment = |id: &str, destination: u8, paid| SettledPayment {
		id: id.to_string(),
		amount: 4_000_000,
		destination: vec![destination; 32],
		created_at_ms: CREATED,
		settled_at_ms: CREATED + 9,
		paid,
	};
	let payments = || {
		vec![
			payment("in-flight", 0x11, 4_000_000),
			payment("paid", 0x22, 3_900_000),
			payment("failed", 0x33, 0),
		]
	};

	let taken = futures::executor::block_on(runtime.adopt_getcash_history(
		&getcash,
		top_ups(),
		payments(),
	));
	let again = futures::executor::block_on(runtime.adopt_getcash_history(
		&getcash,
		top_ups(),
		payments(),
	));
	let mut history: Vec<_> = runtime
		.funding_history()
		.into_iter()
		.map(|summary| (summary.intent, summary.provider_id == Some(getcash.clone()), summary.stage))
		.collect();
	history.sort_by(|a, b| a.0.cmp(&b.0));
	// The paid payment went to the key of a bank sale getcash still stores,
	// so its row says what that sale ran on and quoted.
	let ran_on = runtime
		.funding_history()
		.into_iter()
		.find(|summary| summary.intent == "payment:paid")
		.and_then(|summary| Some((summary.choice?, summary.reference)))
		.map(|(choice, reference)| {
			(choice.rail, choice.asset, choice.quote.receive_amount, reference)
		});
	assert_eq!(
		ran_on,
		Some((crate::latest::FundingRail::Bank, "EUR".to_string(), 340, Some("mfr-2".to_string())))
	);
	runtime.role.session_state().clear_session();
	let signed_out =
		futures::executor::block_on(runtime.adopt_getcash_history(&getcash, top_ups(), payments()));

	let failed = |stage: &FundingStage| matches!(stage, FundingStage::Failed { .. });
	assert_eq!(
		(
			taken,
			again,
			signed_out.is_err(),
			runtime.funding_session("usdt:1").is_some(),
			history.iter().map(|row| (row.0.as_str(), row.1, failed(&row.2))).collect::<Vec<_>>(),
			history.iter().find(|row| row.0 == "payment:paid").map(|row| row.2.clone()),
			history.iter().find(|row| row.0.ends_with(&"0a".repeat(32))).map(|row| row.2.clone()),
		),
		(
			Ok(()),
			Ok(()),
			true,
			true,
			vec![
				("payment:failed", true, true),
				("payment:paid", true, false),
				(format!("top-up:{}", "0a".repeat(32)).as_str(), true, false),
				(format!("top-up:{}", "0b".repeat(32)).as_str(), true, true),
				("usdt:1", true, false),
			],
			Some(FundingStage::Released { debited: 3_900_000, settled_at_ms: CREATED + 9 }),
			Some(FundingStage::Delivered { credited: 2_400_000, settled_at_ms: CREATED }),
		)
	);
}

/// With nobody signed in there is no wallet to store the values for, so
/// nothing is stored and nothing adopted.
#[test]
fn getcash_values_are_refused_while_nobody_is_signed_in() {
	use crate::{host_logic::funding::getcash_jobs::TOP_UPS_KEY, platform::ProductValue};

	let platform = Arc::new(StubPlatform::default());
	let runtime = activated_signing_runtime(platform.clone());
	runtime.role.session_state().clear_session();
	let getcash = ProductId::for_test("getcash.testnet");

	let result = futures::executor::block_on(runtime.adopt_getcash_funding(
		&getcash,
		vec![ProductValue { key: TOP_UPS_KEY.to_string(), value: getcash_top_up_jobs("dot:1") }],
	));

	let stored = platform.local_storage.lock().expect("local storage mutex poisoned");
	assert_eq!(
		(result.is_err(), stored.keys().any(|key| key.contains("getcash"))),
		(true, false)
	);
}
