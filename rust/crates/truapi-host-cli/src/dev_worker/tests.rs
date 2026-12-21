use std::sync::Arc;

use truapi::{
	FrameSink, HostRuntime, SigningHost, Spawner, WorkerExecution, WorkerOpenError, WorkerState,
	latest::HostPlatform,
	platform::{HostInfo, PlatformInfo, ProductId, SigningHostConfig},
};

use super::{BoundWorker, DevWorkerEngine};
use crate::chain::ChainBackend;

struct NoFrames;

impl FrameSink for NoFrames {
	fn emit_frame(&self, _frame: Vec<u8>) {}
}

/// The product `dev` serves in these tests.
fn served() -> ProductId {
	ProductId::for_test("localhost:3000")
}

/// A signing host on the default network, whose deadlines run on the test's
/// runtime.
fn host() -> Arc<HostRuntime<SigningHost>> {
	let network = crate::network::Network::default().bundled_stack(ChainBackend::Rpc);
	let platform = crate::platform::CliPlatform::new(
		&network,
		None,
		crate::platform::ApprovalPolicy::AutoAccept,
		None,
	);
	let config = SigningHostConfig::new(
		HostInfo {
			name: "Dev worker test".into(),
			icon: None,
			version: None,
			platform: HostPlatform::Cli,
		},
		PlatformInfo { kind: Some("test".into()), version: None },
		network.core_stack(),
	)
	.expect("the default network configures a signing host");
	let spawner = Spawner::new(tokio::runtime::Handle::current());
	Arc::new(HostRuntime::<SigningHost>::new(platform, config, spawner))
}

fn installed() -> (Arc<HostRuntime<SigningHost>>, Arc<DevWorkerEngine>) {
	let host = host();
	let engine = DevWorkerEngine::new(served());
	assert!(engine.install(&host), "a new host takes the engine");
	(host, engine)
}

async fn connect(
	host: &Arc<HostRuntime<SigningHost>>,
	engine: &DevWorkerEngine,
	query: Option<&str>,
) -> Result<BoundWorker, WorkerOpenError> {
	let open = |execution: &Arc<WorkerExecution>| {
		host.worker_product_runtime(execution, Arc::new(NoFrames))
	};
	engine.connect(&served(), query, open).await
}

/// The page opened a Worker before anything needed one: the connection holds
/// the Worker itself, and the core tracks it as the attempt it started.
#[tokio::test]
async fn a_connection_holds_the_worker_the_core_tracks() {
	let (host, engine) = installed();

	let bound = connect(&host, &engine, None).await.expect("the connection opens");

	assert_eq!(
		host.workers().state(&served()),
		WorkerState::Pending,
		"the Worker is held, and runs once the connection handshakes"
	);
	let starts = engine.pending.subscribe();
	drop(bound);
	assert_eq!(
		host.workers().state(&served()),
		WorkerState::Idle,
		"with no one else holding it, a closed connection leaves no Worker to start"
	);
	assert!(
		!starts.has_changed().expect("the engine is alive"),
		"the hold goes before the attempt fails, so the core starts no Worker only to stop it"
	);
}

/// Something in the core holds the Worker, for example the screen of a
/// product room. When the page's Worker connection closes, the core starts
/// the Worker again, and that attempt waits for the page's next connection.
#[tokio::test]
async fn a_closed_connection_leaves_an_attempt_for_the_next_one() {
	let (host, engine) = installed();
	let _screen = host.hold_worker(&served()).expect("the stack serves the product");
	let first = connect(&host, &engine, None).await.expect("the connection opens");
	let first_attempt = first.binding.attempt.id();

	drop(first);

	let waiting = engine.pending.borrow().as_ref().map(|attempt| attempt.id());
	assert!(
		waiting.is_some_and(|id| id != first_attempt),
		"the core starts the Worker again for its holder"
	);
	let second = connect(&host, &engine, None).await.expect("the next one serves it");
	assert_eq!(Some(second.binding.attempt.id()), waiting);
}

/// A page reload, or a second page, opens another Worker connection while
/// one serves the Worker. The core replaces the Worker, as after an update,
/// and closes the connection that served it before.
#[tokio::test]
async fn a_displaced_bridge_cannot_reclaim_the_worker_on_redial() -> anyhow::Result<()> {
	let (host, engine) = installed();
	let old_page = engine.new_page().await?;
	let first = connect(&host, &engine, Some(&old_page)).await?;
	let new_page = engine.new_page().await?;
	let second = connect(&host, &engine, Some(&new_page)).await?;

	assert!(*first.closed.borrow(), "the core closed the connection it replaced");
	assert_ne!(second.binding.attempt.id(), first.binding.attempt.id());
	assert_eq!(connect(&host, &engine, Some(&old_page)).await.err(), Some(WorkerOpenError::Closed));
	assert!(!*second.closed.borrow(), "a redial cannot displace the new page");
	let (other, restarted) = installed();
	assert_eq!(
		connect(&other, &restarted, Some(&new_page)).await.err(),
		Some(WorkerOpenError::Closed)
	);
	assert_eq!(other.workers().state(&served()), WorkerState::Idle);
	Ok(())
}

#[tokio::test]
async fn a_failed_open_never_falls_back_to_an_untracked_worker() {
	let (host, engine) = installed();
	let rejected = DevWorkerEngine::new(served());
	assert!(!rejected.install(&host), "the host already has an engine");
	assert!(rejected.observe().is_none(), "a rejected engine is not installed");
	assert_eq!(connect(&host, &rejected, None).await.err(), Some(WorkerOpenError::Closed));
	let result = engine.connect(&served(), None, |_| Err(WorkerOpenError::WrongHost)).await;
	assert_eq!(result.err(), Some(WorkerOpenError::WrongHost));
	assert_eq!(host.workers().state(&served()), WorkerState::Idle);
}

/// `dev` runs the Worker of the product it serves only. It starts no other,
/// so an attempt for another product never waits for a page.
#[tokio::test]
async fn the_engine_starts_no_worker_of_another_product() {
	let (host, engine) = installed();

	let _hold = host
		.hold_worker(&ProductId::for_test("localhost:3001"))
		.expect("the stack serves the product");

	assert!(engine.take().is_none(), "another product cannot take the pending slot");
}
