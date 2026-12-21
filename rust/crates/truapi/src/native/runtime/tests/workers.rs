use crate::{
	HostRuntime, NativeMaterialsObserver, NativeSubscription, ProductId, RendererObserver, Spawner,
	WorkerAttempt, WorkerEngine, WorkerExecution, WorkerLaunch, WorkerObserver, WorkerState,
	WsBridgeStartError,
	native::{
		ExecutionCallbacks, HostRejection, HostRuntimeConfig, NativeProductExecution,
		NativeTrUApiHostRuntime,
		tests::{
			EventCallbacks, bridge_closed_leaving, handshake_frame, native_host_runtime_config,
			text_chat_action,
		},
	},
};
use futures::StreamExt;
use std::{
	sync::{
		Arc, Mutex, OnceLock,
		atomic::{AtomicBool, Ordering},
		mpsc,
	},
	time::Duration,
};
use truapi::latest;

#[derive(Default)]
struct RecordingEngine {
	close_next_start: AtomicBool,
	starts: Mutex<Vec<Arc<WorkerAttempt>>>,
	stops: Arc<Mutex<Vec<u64>>>,
}

impl WorkerEngine for RecordingEngine {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		if self.close_next_start.swap(false, Ordering::Relaxed) {
			let owner = open(&attempt).unwrap();
			let borrowed = owner.worker.as_ref().unwrap().clone();
			owner.start_ws_bridge(0).unwrap();
			owner.shutdown();
			assert!(self.stops.lock().unwrap().is_empty(), "the attempt is still starting");
			std::assert_matches!(
				borrowed.publish_chat_action(text_chat_action("retired")),
				Err(crate::ProductRuntimeError::Closed)
			);
			std::assert_matches!(owner.start_ws_bridge(0), Err(WsBridgeStartError::Io(_)));
			assert!(
				owner.transport.bridge_token.lock().unwrap().is_none(),
				"a shut down execution holds no bridge registration"
			);
		}
		let id = attempt.id();
		self.starts.lock().unwrap().push(attempt);
		let stops = self.stops.clone();
		Arc::new(move || stops.lock().unwrap().push(id))
	}
}

impl RecordingEngine {
	fn latest(&self) -> Arc<WorkerAttempt> {
		self.starts.lock().unwrap().last().unwrap().clone()
	}
}

fn setup() -> (Arc<NativeTrUApiHostRuntime>, Arc<RecordingEngine>, ProductId) {
	setup_with(native_host_runtime_config())
}

fn setup_with(
	config: HostRuntimeConfig,
) -> (Arc<NativeTrUApiHostRuntime>, Arc<RecordingEngine>, ProductId) {
	let views = Arc::new(RecordingEngine::default());
	let runtime = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		config,
		views.clone(),
	)
	.unwrap();
	(runtime, views, ProductId::for_test("shared.dot"))
}

#[test]
fn a_queued_start_receives_the_host_opener_during_installation() {
	use crate::runtime::worker_manager::BoundWorkerOpener;

	struct RecordOpener(mpsc::Sender<Arc<BoundWorkerOpener>>);
	impl WorkerEngine for RecordOpener {
		fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
			self.0.send(attempt.opener().unwrap()).unwrap();
			Arc::new(|| {})
		}
	}

	let (opener, _, product) = setup();
	let (config, _) = crate::test_support::runtime_config(product.as_str());
	let runtime = HostRuntime::<crate::PairingHost>::new(
		Arc::new(crate::test_support::StubPlatform::default()),
		config,
		Spawner::for_test(),
	);
	let _claim = runtime.hold_worker(&product).unwrap();
	let (sender, received) = mpsc::channel();
	let opener: Arc<BoundWorkerOpener> = opener;
	runtime
		.workers()
		.install_host_engine(opener.clone(), Arc::new(RecordOpener(sender)), None);
	assert!(
		Arc::ptr_eq(&received.try_recv().unwrap(), &opener),
		"a start queued before installation opens on the host being installed"
	);
}

fn open(attempt: &WorkerAttempt) -> Result<Arc<NativeProductExecution>, HostRejection> {
	let callbacks = Arc::new(EventCallbacks::new());
	attempt.open_execution(ExecutionCallbacks {
		host: callbacks.clone(),
		chat: Some(callbacks),
		game: None,
	})
}

#[tokio::test]
async fn permission_revocation_stops_the_worker_without_retrying_it() {
	use crate::platform::{PermissionAuthorizationRequest, PermissionAuthorizationStatus};

	let (runtime, views, product) = setup();
	let claim = runtime.claim_worker(product.clone()).unwrap();
	let attempt = views.latest();
	let owner = open(&attempt).unwrap();
	let url = bridge_url(&owner);
	let _socket = dial(&url).await;
	assert!(attempt.module_started());

	runtime
		.set_permission_authorization_status(
			product.clone(),
			PermissionAuthorizationRequest::Remote(latest::RemotePermissionRequest {
				permission: latest::RemotePermission::ChainSubmit,
			}),
			PermissionAuthorizationStatus::Denied,
		)
		.await
		.unwrap();

	assert!(owner.is_closed());
	assert_eq!(*views.stops.lock().unwrap(), [attempt.id()]);
	assert!(!attempt.failed("retired engine stopped"));
	assert_eq!(views.starts.lock().unwrap().len(), 1);
	drop(claim);
	let _new_claim = runtime.claim_worker(product).unwrap();
	assert_ne!(views.latest().id(), attempt.id());
}

struct RenderObserver;

impl RendererObserver for RenderObserver {
	fn on_update(&self, _node: latest::RendererNode) {}
	fn on_complete(&self) {}
	fn on_error(&self, _reason: String) {}
}

type ClientSocket =
	tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Open a socket on the bridge at `url` and complete the product handshake over it.
async fn dial(url: &str) -> ClientSocket {
	let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
	send_handshake(&mut socket, truapi::WIRE_CODEC_VERSION).await;
	socket
}

/// Returns once the host has answered, so the connection's state is settled.
async fn send_handshake(socket: &mut ClientSocket, codec_version: u8) {
	use futures::SinkExt;

	socket.send(handshake_frame(codec_version)).await.unwrap();
	let _response = socket.next().await.unwrap().unwrap();
}

fn bridge_url(owner: &Arc<NativeProductExecution>) -> String {
	let endpoint = owner.start_ws_bridge(0).unwrap();
	format!("ws://127.0.0.1:{}/?t={}", endpoint.port, endpoint.token)
}

async fn connect(owner: &Arc<NativeProductExecution>) -> ClientSocket {
	let socket = dial(&bridge_url(owner)).await;
	crate::test_support::wait_until(
		|| owner.worker.as_ref().unwrap().is_connected(),
		"authenticated socket installed product control",
	);
	socket
}

async fn render_over(
	execution: &WorkerExecution,
	socket: &mut ClientSocket,
) -> Arc<NativeSubscription> {
	use parity_scale_codec::Decode;
	let subscription = execution
		.render(
			latest::ProductRendererRenderRequest {
				context: latest::RenderContext::PocketCard { card_id: "weather".into() },
				payload: vec![],
			},
			Arc::new(RenderObserver),
		)
		.unwrap();
	let start = tokio::time::timeout(Duration::from_secs(5), socket.next())
		.await
		.unwrap()
		.unwrap()
		.unwrap()
		.into_data();
	let request = crate::frame::ProtocolMessage::decode(&mut &start[..]).unwrap();
	assert_eq!(request.payload.message_type, crate::frame::MESSAGE_TYPE_START);
	subscription
}

#[tokio::test]
async fn a_chat_claim_can_only_release_its_own_share_of_the_pocket_worker() {
	let (host, views, product) = setup();
	let chat = host.claim_worker(product.clone()).unwrap();
	let pocket = host.claim_worker(product.clone());
	let core_hold = host.runtime.hold_worker(&product).unwrap();
	let boot = views.latest();
	let owner = open(&boot).unwrap();
	assert!(open(&boot).is_err(), "the engine must keep the execution it already opened");
	assert!(running(&host, &product).is_none(), "opening an execution alone cannot serve a render");
	assert!(boot.module_started(), "a current attempt accepts its module start");
	assert!(running(&host, &product).is_none(), "acknowledgement alone cannot serve a render");
	let workers = host.workers();
	assert!(!workers.ran(&product), "a worker that cannot serve yet counts as never having run");
	let mut socket = connect(&owner).await;
	crate::test_support::wait_until(
		|| running(&host, &product).is_some(),
		"connected worker published",
	);
	assert!(workers.ran(&product), "the manager must record a running worker to end a crash run");
	let consumer = running(&host, &product).unwrap();
	let transport = Arc::downgrade(&owner.transport);
	drop(owner);
	chat.release();
	chat.release();
	drop(chat);
	assert!(
		views.stops.lock().unwrap().is_empty(),
		"a chat claim released twice must not release the pocket's share"
	);
	let _render = render_over(&consumer, &mut socket).await;
	drop(pocket);
	assert!(running(&host, &product).is_some(), "the core hold keeps the same worker running");
	drop(core_hold);
	assert!(
		transport.upgrade().is_none(),
		"a retained consumer must not keep the transport alive after release"
	);
	assert!(
		running(&host, &product).is_none(),
		"no worker is published once its last claim is released"
	);
	std::assert_matches!(
		consumer.publish_chat_action(text_chat_action("closed")),
		Err(crate::ProductRuntimeError::Closed)
	);
	assert_eq!(
		(views.starts.lock().unwrap().len(), views.stops.lock().unwrap().clone()),
		(1, vec![boot.id()])
	);
}

#[tokio::test]
async fn material_failures_follow_the_worker_that_drew_the_tree_across_reload() {
	use truapi::versioned::{
		FromLatest, IntoLatest, Versioned, renderer::HostRendererFailureSubscribeRequest,
	};

	let (host, engine, product) =
		setup_with(HostRuntimeConfig { materials_enabled: true, ..native_host_runtime_config() });
	let _claim = host.claim_worker(product.clone());
	let attempt = engine.latest();
	let owner = open(&attempt).unwrap();
	let _socket = connect(&owner).await;
	assert!(attempt.module_started(), "a current attempt accepts its module start");
	let subscribe = |owner: &NativeProductExecution| {
		let admin = owner.admin();
		let failures = futures::executor::block_on(truapi::api::Renderer::failure_subscribe(
			admin.product_runtime().as_ref(),
			&truapi::CallContext::with_request_id("failures".into()),
			HostRendererFailureSubscribeRequest::from_latest(
				(),
				HostRendererFailureSubscribeRequest::LATEST,
			),
		));
		(admin, failures)
	};
	let (admin, mut failures) = subscribe(&owner);
	let context = latest::RenderContext::PocketCard { card_id: "stamps".into() };
	let node = |layers| latest::RendererNode::Materials {
		props: latest::MaterialsProps { layers },
		children: Vec::new(),
	};
	let shader = b"// @material 1\nvec4 material(vec2 uv) { return texture(r_input, uv); }\n";
	let material = host.runtime.keep_material(shader.to_vec()).await.unwrap();
	let layer = latest::MaterialInstance { material, args: Vec::new() };
	let over_limit = node(vec![layer.clone(); 17]);
	let limit_failure = |context| latest::HostRendererFailureSubscribeItem {
		context,
		node: 0,
		material: None,
		reason: latest::MaterialFailure::LimitExceeded,
	};
	let (sender, _updates) = mpsc::channel();
	let _limited = owner.resolve_materials(
		over_limit.clone(),
		context.clone(),
		true,
		Box::new(sender.clone()),
	);
	assert_eq!(
		crate::test_support::next(&mut failures).unwrap().unwrap().into_latest(),
		limit_failure(context.clone())
	);
	assert!(
		!admin.product_runtime().connection().recently_tapped(),
		"a reported material failure is not a user tap"
	);

	let (old_sender, updates) = mpsc::channel();
	let observed = running(&host, &product).unwrap();
	let old = host
		.resolve_worker_materials(
			observed,
			node(vec![layer]),
			context.clone(),
			true,
			Box::new(old_sender),
		)
		.unwrap();
	let initial = updates.recv_timeout(Duration::from_secs(5)).unwrap();
	std::assert_matches!(initial.nodes.as_slice(), [crate::NodeMaterials::Ready { .. }]);
	host.reload_worker(product);
	let replacement = open(&engine.latest()).unwrap();
	let (_admin, mut failures) = subscribe(&replacement);
	old.report(0, Some(material), latest::MaterialFailure::Unsupported);
	let offline = updates.recv_timeout(Duration::from_secs(5)).unwrap();
	assert_eq!(
		offline.nodes,
		[crate::NodeMaterials::Plain { reason: latest::MaterialFailure::Unsupported }]
	);

	let _current =
		replacement.resolve_materials(over_limit, context.clone(), true, Box::new(sender));
	assert_eq!(
		crate::test_support::next(&mut failures).unwrap().unwrap().into_latest(),
		limit_failure(context)
	);
}

impl NativeMaterialsObserver for mpsc::Sender<crate::ResolvedMaterials> {
	fn on_resolved(&self, materials: crate::ResolvedMaterials) {
		let _ = self.send(materials);
	}
}

/// The execution an observer registering now is told of, if the worker runs.
fn running(runtime: &NativeTrUApiHostRuntime, product: &ProductId) -> Option<Arc<WorkerExecution>> {
	let (send, receive) = mpsc::channel();
	let _observing = runtime.observe_worker_execution(product.clone(), Arc::new(Observer(send)));
	match receive.recv_timeout(Duration::from_secs(5)).unwrap().unwrap() {
		WorkerState::Running { execution } => Some(execution),
		WorkerState::Idle | WorkerState::Pending => None,
	}
}

struct Observer(mpsc::Sender<Option<WorkerState>>);

impl WorkerObserver for Observer {
	fn changed(&self, state: WorkerState) {
		let _ = self.0.send(Some(state));
	}

	fn finished(&self) {
		let _ = self.0.send(None);
	}
}

#[tokio::test]
async fn releasing_a_claim_ends_only_its_own_waits() {
	let (runtime, views, product) = setup();
	let chat = runtime.claim_worker(product.clone()).unwrap();
	let pocket = runtime.claim_worker(product.clone()).unwrap();
	let (chat_send, chat_states) = mpsc::channel();
	let (pocket_send, pocket_states) = mpsc::channel();
	let _chat_wait = chat.wait_for_execution(Arc::new(Observer(chat_send.clone()))).unwrap();
	let _pocket_wait = pocket.wait_for_execution(Arc::new(Observer(pocket_send))).unwrap();
	chat.release();
	assert_eq!(chat_states.recv_timeout(Duration::from_secs(5)).unwrap(), None);

	let attempt = views.latest();
	let owner = open(&attempt).unwrap();
	attempt.module_started();
	let _socket = connect(&owner).await;
	let execution = running(&runtime, &product).unwrap();
	let next = || pocket_states.recv_timeout(Duration::from_secs(5)).unwrap();
	assert_eq!([next(), next()], [Some(WorkerState::Running { execution }), None]);
	assert!(
		chat.wait_for_execution(Arc::new(Observer(chat_send))).is_none(),
		"a released claim cannot borrow another consumer's execution"
	);
}

#[tokio::test]
async fn an_observer_waits_in_pending_while_a_failed_worker_is_retried() {
	let (runtime, views, product) = setup();
	let (send, receive) = mpsc::channel();
	let _subscription = runtime.observe_worker_execution(product.clone(), Arc::new(Observer(send)));
	let next = || receive.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
	std::assert_matches!(next(), WorkerState::Idle);
	views.close_next_start.store(true, Ordering::Relaxed);
	let claim = runtime.claim_worker(product.clone());
	std::assert_matches!(next(), WorkerState::Pending);
	assert_eq!(views.starts.lock().unwrap().len(), 2);
	let retry = views.latest();
	let owner = open(&retry).unwrap();
	let mut socket = connect(&owner).await;
	assert!(retry.module_started(), "a current attempt accepts its module start");
	let WorkerState::Running { execution } = next() else {
		panic!("a consumer waiting through the failed start must receive the retry's execution");
	};
	let _render = render_over(&execution, &mut socket).await;
	retry.failed("renderer lost");
	std::assert_matches!(
		execution.publish_chat_action(text_chat_action("retired")),
		Err(crate::ProductRuntimeError::Closed)
	);
	std::assert_matches!(next(), WorkerState::Pending);
	drop(claim);
	std::assert_matches!(next(), WorkerState::Idle);
}

#[tokio::test]
async fn a_stale_attempt_cannot_open_publish_or_stop_a_replacement() {
	let (runtime, views, product) = setup();
	let old_claim = runtime.claim_worker(product.clone()).unwrap();
	let old = views.latest();
	let _old_owner = open(&old).unwrap();
	old_claim.release();
	assert!(!old.module_started(), "releasing the last claim cancels the unfinished boot");
	let _new_claim = runtime.claim_worker(product.clone());
	let current = views.latest();
	assert!(open(&old).is_err(), "a retired attempt cannot open an execution");
	let current_owner = open(&current).unwrap();
	let _socket = connect(&current_owner).await;
	assert!(!old.module_started(), "a retired attempt cannot start its replacement's module");
	assert!(
		running(&runtime, &product).is_none(),
		"a stale module start must not publish the replacement"
	);
	assert!(current.module_started(), "a current attempt accepts its module start");
	old.failed("late renderer loss");
	running(&runtime, &product)
		.unwrap()
		.publish_chat_action(text_chat_action("new"))
		.unwrap();
	assert_eq!(*views.stops.lock().unwrap(), vec![old.id()]);
}

/// A host addresses a press by product, so it needs no execution of its own to
/// follow across restarts.
#[tokio::test]
async fn a_press_reaches_the_products_worker_only_while_it_runs() {
	let (runtime, views, product) = setup();
	let press = || latest::HostRendererActionSubscribeItem {
		context: latest::RenderContext::PocketCard { card_id: "card".to_string() },
		action_id: "open".to_string(),
		payload: Vec::new(),
	};
	let _claim = runtime.claim_worker(product.clone());
	std::assert_matches!(
		runtime.publish_worker_renderer_action(product.clone(), press()),
		Err(crate::ProductRuntimeError::NotConnected)
	);
	let boot = views.latest();
	let owner = open(&boot).unwrap();
	let _socket = connect(&owner).await;
	assert!(boot.module_started(), "a current attempt accepts its module start");
	runtime.publish_worker_renderer_action(product, press()).unwrap();
}

#[tokio::test]
async fn signing_out_revokes_open_workers_and_cancels_pending_starts() {
	let (runtime, views, first) = setup();
	let second = ProductId::for_test("second.dot");
	let _first = runtime.claim_worker(first.clone());
	let boot = views.latest();
	let owner = open(&boot).unwrap();
	let _socket = connect(&owner).await;
	assert!(boot.module_started(), "a current attempt accepts its module start");
	let consumer = running(&runtime, &first).unwrap();
	let _second = runtime.claim_worker(second.clone());
	let pending = views.latest();
	let (send, changes) = mpsc::channel();
	let _observer = runtime.observe_worker_execution(second.clone(), Arc::new(Observer(send)));
	runtime.shutdown_product_workers();
	runtime.shutdown_product_workers();
	std::assert_matches!(
		changes.recv_timeout(Duration::from_secs(5)).unwrap(),
		Some(WorkerState::Pending)
	);
	std::assert_matches!(
		changes.recv_timeout(Duration::from_secs(5)).unwrap(),
		Some(WorkerState::Idle)
	);
	assert!(
		changes.recv_timeout(Duration::from_secs(5)).unwrap().is_none(),
		"signing out finishes the observation after its last state"
	);
	let _closed = runtime.claim_worker(second);
	let mut stops = views.stops.lock().unwrap().clone();
	stops.sort_unstable();
	assert_eq!((views.starts.lock().unwrap().len(), stops), (2, vec![boot.id(), pending.id()]));
	std::assert_matches!(
		consumer.publish_chat_action(text_chat_action("closed")),
		Err(crate::ProductRuntimeError::Closed)
	);
	assert!(open(&pending).is_err(), "a start cancelled by signing out cannot open an execution");
}

#[test]
fn an_attempt_can_only_open_on_its_issuing_host() {
	let (first, first_engine, product) = setup();
	let (second, second_engine, _) = setup();
	let _first_claim = first.claim_worker(product.clone());
	let _second_claim = second.claim_worker(product.clone());
	let expired = first_engine.latest();
	let current = second_engine.latest();
	assert_eq!((expired.id(), current.product_id()), (current.id(), product));
	drop(first);
	assert!(open(&expired).is_err(), "an attempt cannot open after its issuing host is dropped");
	let _owner = open(&current).unwrap();
	assert!(open(&current).is_err(), "an attempt opens only one execution");
}

#[tokio::test]
async fn only_the_issuing_host_resolves_a_workers_materials() {
	let (first, engine, product) = setup();
	let (other, other_engine, _) = setup();
	let _other_claim = other.claim_worker(product.clone());
	let other_attempt = other_engine.latest();
	let other_owner = open(&other_attempt).unwrap();
	let _other_socket = connect(&other_owner).await;
	assert!(other_attempt.module_started(), "a current attempt accepts its module start");
	let _claim = first.claim_worker(product.clone());
	let attempt = engine.latest();
	let owner = open(&attempt).unwrap();
	let _socket = connect(&owner).await;
	assert!(attempt.module_started(), "a current attempt accepts its module start");
	let execution = running(&first, &product).unwrap();
	let context = latest::RenderContext::PocketCard { card_id: "weather".into() };
	let (sender, _) = mpsc::channel();
	let resolved = other.resolve_worker_materials(
		execution,
		latest::RendererNode::Nil,
		context,
		true,
		Box::new(sender),
	);
	std::assert_matches!(resolved.map(drop), Err(crate::ProductRuntimeError::Denied));
}

#[tokio::test]
async fn dropping_the_runtime_stops_a_worker_even_while_its_execution_is_held() {
	let (runtime, engine, product) = setup();
	let _claim = runtime.claim_worker(product);
	let attempt = engine.latest();
	let _execution = open(&attempt).unwrap();
	drop(runtime);
	let stopped = engine.stops.lock().unwrap().clone();
	assert_eq!(stopped, [attempt.id()]);
}

/// Ends the session from inside its second `start` call.
#[derive(Default)]
struct EndsSessionWhileStarting {
	runtime: OnceLock<std::sync::Weak<NativeTrUApiHostRuntime>>,
	starting: Arc<AtomicBool>,
	starts: Mutex<Vec<u64>>,
	stops: Arc<Mutex<Vec<EngineStop>>>,
}

#[derive(Debug, Clone, PartialEq)]
struct EngineStop {
	attempt: u64,
	during_start: bool,
	session_unlocked: bool,
}

impl WorkerEngine for EndsSessionWhileStarting {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let id = attempt.id();
		let mut starts = self.starts.lock().unwrap();
		starts.push(id);
		let end_session = starts.len() == 2;
		drop(starts);
		let runtime = self.runtime.get().unwrap().clone();
		if end_session {
			self.starting.store(true, Ordering::Relaxed);
			runtime.upgrade().unwrap().shutdown_product_workers();
			self.starting.store(false, Ordering::Relaxed);
		}
		let stops = self.stops.clone();
		let starting = self.starting.clone();
		Arc::new(move || {
			stops.lock().unwrap().push(EngineStop {
				attempt: id,
				during_start: starting.load(Ordering::Relaxed),
				session_unlocked: runtime.upgrade().unwrap().workers().is_unlocked(),
			});
		})
	}
}

#[tokio::test]
async fn ending_a_session_stops_its_attempts_unlocked_and_never_one_still_starting() {
	let host = Arc::new(EndsSessionWhileStarting::default());
	let runtime = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
		host.clone(),
	)
	.unwrap();
	host.runtime.set(Arc::downgrade(&runtime)).unwrap();
	let _idle = runtime.claim_worker(ProductId::for_test("idle.dot"));
	let _ending = runtime.claim_worker(ProductId::for_test("ending.dot"));
	let starts = host.starts.lock().unwrap().clone();
	assert_eq!(
		host.stops.lock().unwrap().clone(),
		vec![
			EngineStop { attempt: starts[0], during_start: true, session_unlocked: true },
			EngineStop { attempt: starts[1], during_start: false, session_unlocked: true },
		],
		"the idle attempt is stopped before the session end returns, with the engine free to call \
		 back, and the one being started only after its start call returned"
	);
}

#[tokio::test]
async fn a_claimed_worker_stays_pending_until_its_replacement_runs() {
	use WorkerState::{Idle, Pending, Running};

	let (runtime, views, product) = setup();
	runtime.reload_worker(product.clone());
	assert!(
		views.starts.lock().unwrap().is_empty(),
		"reloading an unclaimed product starts no worker"
	);
	let claim = runtime.claim_worker(product.clone()).unwrap();
	let old = views.latest();
	let owner = open(&old).unwrap();
	let (send, receive) = mpsc::channel();
	let _observer = runtime.observe_worker_execution(product.clone(), Arc::new(Observer(send)));
	let next = || receive.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
	std::assert_matches!(next(), Pending);
	assert!(old.module_started(), "a current attempt accepts its module start");
	let _socket = connect(&owner).await;
	std::assert_matches!(next(), Running { .. });
	runtime.reload_worker(product.clone());
	let update = views.latest();
	std::assert_matches!(next(), Pending, "reload keeps the existing claim");
	std::assert_matches!(
		owner.worker.as_ref().unwrap().publish_chat_action(text_chat_action("old")),
		Err(crate::ProductRuntimeError::Closed)
	);
	let new_owner = open(&update).unwrap();
	assert!(update.module_started(), "a current attempt accepts its module start");
	let _new_socket = connect(&new_owner).await;
	std::assert_matches!(next(), Running { .. });
	claim.release();
	std::assert_matches!(next(), Idle);
	old.failed("stale during reload");
	runtime.reload_worker(product);
	assert_eq!(
		(views.starts.lock().unwrap().len(), views.stops.lock().unwrap().clone()),
		(2, vec![old.id(), update.id()])
	);
}

/// A socket alone does not make a worker ready.
///
/// The host calls a worker only over a connection whose product agreed the codec, so a product
/// that speaks another one must not be handed renders it cannot decode.
#[tokio::test]
async fn a_worker_is_ready_only_once_its_product_handshakes() {
	let (runtime, views, product) = setup();
	let _claim = runtime.claim_worker(product.clone());
	let attempt = views.latest();
	let owner = open(&attempt).unwrap();
	assert!(attempt.module_started(), "the first report for a current attempt is accepted");
	let (mut socket, _) = tokio_tungstenite::connect_async(bridge_url(&owner)).await.unwrap();

	send_handshake(&mut socket, truapi::WIRE_CODEC_VERSION + 1).await;
	assert_eq!(
		running(&runtime, &product),
		None,
		"a product that refused the codec cannot decode a render"
	);

	send_handshake(&mut socket, truapi::WIRE_CODEC_VERSION).await;
	assert!(
		running(&runtime, &product).is_some(),
		"a product that agreed the codec can take the host's calls"
	);
}

#[tokio::test]
async fn a_worker_renders_on_the_surviving_socket_until_the_last_one_closes() {
	for close_newest in [false, true] {
		let (runtime, views, product) = setup();
		let _claim = runtime.claim_worker(product.clone());
		let attempt = views.latest();
		let callbacks = Arc::new(EventCallbacks::new());
		let owner = attempt
			.open_execution(ExecutionCallbacks { host: callbacks.clone(), chat: None, game: None })
			.unwrap();
		let url = bridge_url(&owner);
		let (send, receive) = mpsc::channel();
		let _observing =
			runtime.observe_worker_execution(product.clone(), Arc::new(Observer(send)));
		let mut updates =
			core::iter::from_fn(|| receive.recv_timeout(Duration::from_secs(5)).unwrap());
		std::assert_matches!(updates.next(), Some(WorkerState::Pending));
		assert!(attempt.module_started(), "a current attempt accepts its module start");
		let first = dial(&url).await;
		std::assert_matches!(updates.next(), Some(WorkerState::Running { .. }));
		let mut second = dial(&url).await;
		let execution = running(&runtime, &product).unwrap();
		let _newest = render_over(&execution, &mut second).await;
		let (mut closing, mut survivor) =
			if close_newest { (second, first) } else { (first, second) };
		closing.close(None).await.unwrap();
		crate::test_support::wait_until(
			|| bridge_closed_leaving(&callbacks, 1),
			"the bridge has closed one of the two sockets",
		);
		let _render = render_over(&execution, &mut survivor).await;
		survivor.close(None).await.unwrap();
		assert_eq!(
			updates.next(),
			Some(WorkerState::Pending),
			"an overlapping socket must not restart consumers of the same execution"
		);
		let _restored = dial(&url).await;
		std::assert_matches!(updates.next(), Some(WorkerState::Running { .. }));
		assert_eq!(views.starts.lock().unwrap().len(), 1);
	}
}

#[tokio::test]
async fn closing_a_held_workers_transport_replaces_it_immediately() {
	let (runtime, engine, product) = setup();
	let claim = runtime.claim_worker(product.clone()).unwrap();
	let first = engine.latest();
	let owner = open(&first).unwrap();
	let _socket = connect(&owner).await;
	assert!(first.module_started(), "a current attempt accepts its module start");
	let retired = running(&runtime, &product).unwrap();

	owner.shutdown();
	let retry = engine.latest();
	assert_ne!(retry.id(), first.id());
	owner.shutdown();
	assert_eq!(engine.stops.lock().unwrap().as_slice(), [first.id()]);
	std::assert_matches!(
		retired.publish_chat_action(text_chat_action("retired")),
		Err(crate::ProductRuntimeError::Closed)
	);
	let replacement = open(&retry).unwrap();
	let _socket = connect(&replacement).await;
	assert!(retry.module_started(), "a current attempt accepts its module start");
	assert!(running(&runtime, &product).is_some(), "the replacement serves the held claim");

	claim.release();
	std::assert_matches!(runtime.workers().state(&product), crate::WorkerState::Idle);
	assert_eq!(engine.stops.lock().unwrap().as_slice(), [first.id(), retry.id()]);
}
