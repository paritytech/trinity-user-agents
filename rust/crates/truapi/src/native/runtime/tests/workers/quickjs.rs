use super::{
	EventCallbacks, NativeTrUApiHostRuntime, ProductId, native_host_runtime_config, open, running,
};
use crate::{
	WorkerAttempt, latest,
	native::{HostRejection, WorkerEnvironment, WorkerHost, WorkerSource, native_worker_engine},
	test_support,
};
use std::sync::{Arc, Mutex, mpsc};

struct Host {
	entries: Mutex<std::collections::VecDeque<WorkerSource>>,
	opened: mpsc::Sender<Arc<WorkerAttempt>>,
	stopped: mpsc::Sender<u64>,
}

#[async_trait::async_trait]
impl WorkerHost for Host {
	async fn prepare(
		&self,
		attempt: Arc<WorkerAttempt>,
	) -> Result<WorkerEnvironment, HostRejection> {
		let source = self
			.entries
			.lock()
			.unwrap()
			.pop_front()
			.ok_or_else(|| HostRejection::Rejected { reason: "no more entries".into() })?;
		let execution = open(&attempt)?;
		self.opened.send(attempt.clone()).unwrap();
		let stopped = self.stopped.clone();
		execution.worker_environment(
			source,
			Arc::new(move || {
				let _ = stopped.send(attempt.id());
			}),
		)
	}
}

struct Fixture {
	runtime: Arc<NativeTrUApiHostRuntime>,
	product: ProductId,
	opened: mpsc::Receiver<Arc<WorkerAttempt>>,
	stopped: mpsc::Receiver<u64>,
}

fn setup(entries: impl IntoIterator<Item = WorkerSource>) -> Fixture {
	let (opened, starts) = mpsc::channel();
	let (stopped, stops) = mpsc::channel();
	let engine = native_worker_engine(Arc::new(Host {
		entries: Mutex::new(entries.into_iter().collect()),
		opened,
		stopped,
	}));
	let runtime = NativeTrUApiHostRuntime::with_runtime_config(
		Arc::new(EventCallbacks::new()),
		native_host_runtime_config(),
		engine,
	)
	.unwrap();
	Fixture { runtime, product: ProductId::for_test("shared.dot"), opened: starts, stopped: stops }
}

fn installed(script: &str) -> WorkerSource {
	WorkerSource::Installed { source: script.as_bytes().to_vec() }
}

#[test]
fn the_core_runs_the_archive_once_until_the_last_consumer_releases_it() {
	let directory = tempfile::tempdir().unwrap();
	std::fs::write(
		directory.path().join("entry.js"),
		r#"
		truapi.renderer.onRender((request, send) => {
			send({ tag: "String", value: { text: "ready" } });
			while (true) {}
		});
	"#,
	)
	.unwrap();
	let Fixture { runtime, product, opened, stopped } = setup([WorkerSource::Archive {
		root: directory.path().to_str().unwrap().to_string(),
		entrypoint: "entry.js".into(),
	}]);
	let first = runtime.claim_worker(product.clone()).unwrap();
	let second = runtime.claim_worker(product.clone()).unwrap();
	let attempt = opened.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
	first.release();
	test_support::wait_until(
		|| running(&runtime, &product).is_some(),
		"the module and SDK are ready",
	);
	let execution = running(&runtime, &product).unwrap();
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
	second.release();
	assert_eq!(stopped.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), attempt.id());
	assert_eq!(running(&runtime, &product), None);
	assert!(open(&attempt).is_err(), "retired attempts cannot open another execution");
}

#[test]
fn releasing_during_top_level_await_never_publishes_the_execution() {
	let Fixture { runtime, product, opened, stopped } =
		setup([installed("await new Promise(() => {});")]);
	let claim = runtime.claim_worker(product.clone()).unwrap();
	let attempt = opened.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
	let execution = attempt.reserved_execution().unwrap();
	test_support::wait_until(|| execution.is_connected(), "the SDK handshake completed");
	assert_eq!(running(&runtime, &product), None);
	claim.release();
	assert_eq!(stopped.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), attempt.id());
}

#[test]
fn a_rejected_entry_releases_its_services_and_allows_a_retry() {
	let Fixture { runtime, product, opened, stopped } =
		setup([installed("await Promise.reject(new Error('bad entry'));"), installed("")]);
	let _claim = runtime.claim_worker(product.clone()).unwrap();
	let attempt = opened.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
	assert_eq!(stopped.recv_timeout(std::time::Duration::from_secs(3)).unwrap(), attempt.id());
	test_support::wait_until(|| running(&runtime, &product).is_some(), "the retry has started");
	let replacement = opened.try_recv().unwrap();
	assert_eq!(running(&runtime, &product).unwrap().id(), replacement.id());
	assert_ne!(attempt.id(), replacement.id(), "failed attempts cannot be reused");
}

#[tokio::test]
async fn release_aborts_a_development_download_without_waiting_for_the_server() {
	use tokio::{io::AsyncReadExt, net::TcpListener, time::timeout};

	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let url = format!("http://{}/pending.js", listener.local_addr().unwrap());
	let Fixture { runtime, product, opened, stopped } = setup([WorkerSource::Development { url }]);
	let claim = runtime.claim_worker(product.clone()).unwrap();
	let limit = std::time::Duration::from_secs(3);
	let attempt = opened.recv_timeout(limit).unwrap();
	let (mut stream, _) = timeout(limit, listener.accept()).await.unwrap().unwrap();
	let mut request = [0; 1];
	timeout(limit, stream.read_exact(&mut request)).await.unwrap().unwrap();
	claim.release();
	assert_eq!(stopped.recv_timeout(limit).unwrap(), attempt.id());
	assert_eq!(running(&runtime, &product), None);
}

#[test]
fn retirement_releases_services_even_if_the_host_has_not_returned_them_yet() {
	let (host, engine, product) = super::setup();
	let claim = host.claim_worker(product).unwrap();
	let execution = open(&engine.latest()).unwrap();
	let (stopped, observed) = mpsc::channel();
	let resources = Arc::new(move || stopped.send(()).unwrap());
	let environment = execution.worker_environment(installed(""), resources).unwrap();
	claim.release();
	assert_eq!(observed.try_recv(), Ok(()));
	drop(environment);
	assert_eq!(observed.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}
