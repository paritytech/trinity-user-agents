use std::{
	fs,
	path::PathBuf,
	sync::{
		Arc, Mutex, Weak,
		mpsc,
	},
	thread,
	time::{Duration, Instant},
};

use futures::StreamExt;
use truapi::latest;

use super::*;
use crate::{
	PermissionAuthorizationRequest, PermissionAuthorizationStatus, WorkerEngine, WorkerExecution,
	WorkerObserver, WorkerState,
	native::{
		CoreRemoteConfigStore, ExecutionCallbacks, NativeProductExecution, NativeTrUApiHostRuntime,
		tests::{EventCallbacks, native_host_runtime_config},
	},
};

/// How long a test waits for a worker that should report. Only a hang runs into it.
const WAIT: Duration = Duration::from_secs(60);

/// The worker `truapi-worker` replays: the `@parity/truapi` client answering renders.
fn client_worker() -> PathBuf {
	PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../truapi-worker/tests/fixtures/replay/worker")
}

/// A host's worker engine that runs every worker as a script from one folder.
struct FolderEngine {
	folder: PathBuf,
	limits: WorkerLimits,
	network: Arc<Network>,
	started: Mutex<mpsc::Sender<Weak<NativeProductExecution>>>,
	_temporary: Option<tempfile::TempDir>,
}

/// The network as a worker's requests find it: the hosts its product was granted, each
/// request that was made, and one answer for all of them.
#[derive(Default)]
struct Network {
	granted: Vec<String>,
	requests: Mutex<Option<mpsc::Sender<WorkerHttpRequest>>>,
}

impl Network {
	fn granting(hosts: &[&str]) -> (Arc<Self>, mpsc::Receiver<WorkerHttpRequest>) {
		let (requests, made) = mpsc::channel();
		let granted = hosts.iter().map(ToString::to_string).collect();
		(Arc::new(Self { granted, requests: Mutex::new(Some(requests)) }), made)
	}
}

#[async_trait::async_trait]
impl WorkerHttpClient for Network {
	async fn send(&self, request: WorkerHttpRequest) -> Result<WorkerHttpResponse, WorkerHttpError> {
		if let Some(requests) = &*self.requests.lock().unwrap() {
			let _ = requests.send(request);
		}
		Ok(WorkerHttpResponse { status: 200, headers: Vec::new(), body: b"answered".to_vec() })
	}
}

/// The executions a [`FolderEngine`] opened for the attempts it was asked to start, in order.
struct Starts(mpsc::Receiver<Weak<NativeProductExecution>>);

impl Starts {
	fn next(&self) -> Weak<NativeProductExecution> {
		self.0.recv_timeout(WAIT).expect("the core starts another attempt")
	}
}

impl FolderEngine {
	fn serving(folder: PathBuf, limits: WorkerLimits) -> (Arc<Self>, Starts) {
		Self::new(folder, limits, Arc::default(), None)
	}

	/// An engine whose worker is the one module `entry`.
	fn with_entry(entry: &str, limits: WorkerLimits) -> (Arc<Self>, Starts) {
		Self::with_entry_on(entry, limits, Arc::default())
	}

	/// An engine whose worker is the one module `entry` and reaches `network`.
	fn with_entry_on(entry: &str, limits: WorkerLimits, network: Arc<Network>) -> (Arc<Self>, Starts) {
		let temporary = tempfile::tempdir().expect("temporary directory");
		fs::write(temporary.path().join("worker.js"), entry).expect("write the entry module");
		Self::new(temporary.path().to_path_buf(), limits, network, Some(temporary))
	}

	fn new(
		folder: PathBuf,
		limits: WorkerLimits,
		network: Arc<Network>,
		temporary: Option<tempfile::TempDir>,
	) -> (Arc<Self>, Starts) {
		let (started, starts) = mpsc::channel();
		let engine =
			Self { folder, limits, network, started: Mutex::new(started), _temporary: temporary };
		(Arc::new(engine), Starts(starts))
	}
}

impl WorkerEngine for FolderEngine {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let callbacks = Arc::new(EventCallbacks::new());
		let execution = attempt
			.open_execution(ExecutionCallbacks {
				host: callbacks.clone(),
				chat: Some(callbacks),
				game: None,
			})
			.expect("a current attempt opens its execution");
		let _ = self.started.lock().unwrap().send(Arc::downgrade(&execution));
		let time = TimeSettings { time_zone: "UTC".to_string(), hour12: false };
		let script = WorkerScript { root: self.folder.clone(), entry: "worker.js".to_string(), time };
		if !self.network.granted.is_empty() {
			let permission = latest::RemotePermission::Remote { domains: self.network.granted.clone() };
			let request = latest::RemotePermissionRequest { permission };
			execution
				.set_permission_authorization_status(
					PermissionAuthorizationRequest::Remote(request),
					PermissionAuthorizationStatus::Authorized,
				)
				.expect("grant the hosts");
		}
		run_script(execution, script, self.limits.clone(), self.network.clone())
	}
}

struct States(Mutex<mpsc::Sender<WorkerState>>);

impl WorkerObserver for States {
	fn changed(&self, state: WorkerState) {
		let _ = self.0.lock().unwrap().send(state);
	}

	fn finished(&self) {}
}

struct Workers {
	runtime: Arc<NativeTrUApiHostRuntime>,
	product: ProductId,
	states: mpsc::Receiver<WorkerState>,
	_observation: Arc<crate::NativeSubscription>,
}

impl Workers {
	fn run_by(engine: Arc<FolderEngine>) -> Self {
		let runtime = NativeTrUApiHostRuntime::with_runtime_config(
			Arc::new(EventCallbacks::new()),
			native_host_runtime_config(),
			CoreRemoteConfigStore::open(None),
			engine,
		)
		.unwrap();
		let product = ProductId::for_test("shared.dot");
		let (sender, states) = mpsc::channel();
		let observation = runtime
			.observe_worker_execution(product.clone(), Arc::new(States(Mutex::new(sender))));
		Self { runtime, product, states, _observation: observation }
	}

	fn next_state(&self) -> WorkerState {
		self.states.recv_timeout(WAIT).expect("the worker's state changes")
	}

	fn next_running(&self) -> Arc<WorkerExecution> {
		loop {
			let state = self.states.recv_timeout(WAIT).expect("the worker reaches Running");
			if let WorkerState::Running { execution } = state {
				return execution;
			}
		}
	}
}

async fn first_tree(execution: &WorkerExecution, passed: u8) -> latest::RendererNode {
	let request = latest::ProductRendererRenderRequest {
		context: latest::RenderContext::ChatMessage {
			room_id: "room".into(),
			message_id: "message".into(),
			message_type: "truapi-chat-diagnosis".into(),
		},
		payload: format!(r#"{{"step":7,"passed":{passed}}}"#).into_bytes(),
	};
	let mut trees = execution.render_stream(request).expect("a running worker takes a render");
	tokio::time::timeout(WAIT, trees.next())
		.await
		.expect("the worker answers the render")
		.expect("the render stream yields a tree")
		.expect("the worker renders without an error")
}

/// Limits no test here reaches unless it sets a tighter one to test it.
fn roomy() -> WorkerLimits {
	WorkerLimits { turn_budget: WAIT, ..DEFAULT_LIMITS }
}

/// This is the whole path a product's worker takes on a phone. The core starts the
/// script, the client in it connects, and a render the core asks for comes back as a tree.
#[tokio::test]
async fn a_claimed_worker_runs_as_a_script_and_answers_a_render() {
	let (engine, _starts) = FolderEngine::serving(client_worker(), roomy());
	let workers = Workers::run_by(engine);
	let _claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();

	let execution = workers.next_running();
	let tree = first_tree(&execution, 3).await;

	let drawn = format!("{tree:?}");
	assert!(
		drawn.contains("Chat diagnosis · 3 success"),
		"the tree must be the one the worker drew for this request: {drawn}"
	);
}

/// A worker's requests are held to the permission its product has, as its web view's
/// are. The script learns why a request was refused, and a request to a granted host
/// leaves through the host's client.
#[test]
fn a_worker_reaches_only_the_hosts_its_product_was_granted() {
	let (network, requests) = Network::granting(&["granted.example"]);
	let entry = r#"
		fetch("https://denied.example/collect").catch((error) =>
			fetch("https://granted.example/report", { method: "POST", body: error.message }));
	"#;
	let (engine, _starts) = FolderEngine::with_entry_on(entry, roomy(), network);
	let workers = Workers::run_by(engine);
	let _claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();

	let made = requests.recv_timeout(WAIT).expect("the worker makes a request");

	assert_eq!(
		(made.method.as_str(), made.url.as_str(), String::from_utf8_lossy(&made.body).as_ref()),
		(
			"POST",
			"https://granted.example/report",
			"fetch failed: network access to denied.example is not allowed"
		)
	);
}

/// A script that throws while loading never becomes a worker. The core learns that at
/// once and starts it again, as it does for a web view that fails to load.
#[test]
fn a_script_that_throws_while_loading_fails_the_attempt_and_is_started_again() {
	let (engine, opens) =
		FolderEngine::with_entry(r#"throw new Error("no configuration");"#, roomy());
	let workers = Workers::run_by(engine);
	let claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();

	let first = opens.next();
	let second = opens.next();
	claim.release();

	assert!(!first.ptr_eq(&second), "the failed attempt must be followed by a new one");
	assert_eq!(
		[workers.next_state(), workers.next_state(), workers.next_state()],
		[WorkerState::Idle, WorkerState::Pending, WorkerState::Idle],
		"a worker whose script never loaded must not have been published as running"
	);
}

/// A script that stops returning holds a thread and serves nothing. The core must count
/// it as a crash: consumers see the worker go away, and a new attempt starts.
#[test]
fn a_turn_that_runs_past_its_budget_ends_the_worker_and_starts_another() {
	let limits = WorkerLimits { turn_budget: Duration::from_millis(100), ..DEFAULT_LIMITS };
	let (engine, opens) = FolderEngine::with_entry("setTimeout(() => { for (;;) {} }, 0);", limits);
	let workers = Workers::run_by(engine);
	let _claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();

	let first = opens.next();
	let ran = workers.next_running();
	let second = opens.next();

	assert!(!first.ptr_eq(&second), "the stuck worker must be replaced by a new attempt");
	assert!(!ran.is_current(), "the stuck worker must stop taking calls");
}

/// The core keeps each frame a script sends until it has handled it, outside the script's
/// heap limit. The count must refuse a frame past the most it allows, and allow one
/// again as soon as a frame is done.
#[test]
fn frames_past_the_most_the_core_handles_at_once_are_refused_until_one_is_done() {
	let handling = Handling::default();
	let mut held: Vec<Handled> =
		(0..MAX_FRAMES_IN_HANDLING).map(|_| handling.begin().expect("room for a frame")).collect();

	let past_the_bound = handling.begin().is_some();
	held.pop();
	let after_one_is_done = handling.begin().is_some();

	assert_eq!((past_the_bound, after_one_is_done), (false, true));
}

/// Returns once nothing holds `execution`. The worker's thread holds it for as long as the
/// thread lives.
fn wait_for_the_thread_of(execution: &Weak<NativeProductExecution>) {
	let started = Instant::now();
	while execution.strong_count() > 0 {
		assert!(started.elapsed() < WAIT, "the worker's thread is still running");
		thread::sleep(Duration::from_millis(1));
	}
}

/// A consumer can let go of a worker whose script is still loading, for example when the
/// user leaves a chat. The script must not keep a thread after that.
#[test]
fn releasing_a_worker_that_is_still_starting_ends_its_thread() {
	let unlimited = WorkerLimits { turn_budget: Duration::MAX, ..DEFAULT_LIMITS };
	let (engine, opens) = FolderEngine::with_entry("for (;;) {}", unlimited);
	let workers = Workers::run_by(engine);
	let claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();
	let starting = opens.next();
	assert!(starting.strong_count() > 0, "the script's thread holds its execution while it runs");

	claim.release();

	wait_for_the_thread_of(&starting);
}

/// After a product update the app asks for a reload. The consumers keep their claim, and
/// the next worker must be a new script, not the old one still answering.
#[tokio::test]
async fn reloading_a_running_worker_replaces_it_with_a_new_one() {
	let (engine, opens) = FolderEngine::serving(client_worker(), roomy());
	let workers = Workers::run_by(engine);
	let _claim = workers.runtime.claim_worker(workers.product.clone()).unwrap();
	let before = workers.next_running();
	let old_thread = opens.next();

	workers.runtime.reload_worker(workers.product.clone());
	let after = workers.next_running();
	first_tree(&after, 1).await;

	assert!(!before.is_current(), "the replaced worker must stop taking calls");
	wait_for_the_thread_of(&old_thread);
}
