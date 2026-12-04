use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::network::Network;

/// The default network with People at `people_ws`.
fn build_network_with_people_at(people_ws: &str) -> Stack {
	Network::default()
		.bundled_stack(ChainBackend::Rpc)
		.with_chain_edit("People", |chain| chain["rpc"] = serde_json::json!([people_ws]))
}

/// A loopback server that sends `open` on every connection, then closes it.
async fn serve_one_frame_per_connection() -> String {
	let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
		.await
		.expect("bind a loopback listener");
	let url = format!("ws://{}", listener.local_addr().expect("listener address"));
	tokio::spawn(async move {
		loop {
			let (socket, _) = listener.accept().await.expect("accept the client");
			let mut socket = tokio_tungstenite::accept_async(socket)
				.await
				.expect("complete the WebSocket handshake");
			socket.send(Message::text("open")).await.expect("send the first frame");
			socket.close(None).await.expect("close the socket");
		}
	});
	url
}

/// The runtime keeps a chain connection open across calls and replaces it
/// only once its response stream ends. A stream that outlived its socket
/// would leave every later request on that chain waiting forever.
#[tokio::test]
async fn a_closed_socket_ends_the_stream_and_a_new_connection_replaces_it() {
	let network = build_network_with_people_at(&serve_one_frame_per_connection().await);
	let provider = CliChainProvider::new(&network);

	let closed = provider.connect([0; 32]).await.expect("connect to the loopback server");
	let mut responses = closed.responses();
	assert_eq!(responses.next().await.as_deref(), Some("open"));
	let end = tokio::time::timeout(std::time::Duration::from_secs(5), responses.next())
		.await
		.expect("the response stream must end once the socket closes");
	assert_eq!(end, None);

	let replacement = provider.connect([0; 32]).await.expect("connect again");
	assert_eq!(replacement.responses().next().await.as_deref(), Some("open"));
}

/// Where People is routed in tests that must not reach it: nothing listens.
const UNREACHABLE_PEOPLE: &str = "ws://127.0.0.1:1";

/// Whether the chain `genesis` routes to answers with the loopback server's
/// first frame.
async fn reaches_loopback_server(provider: &CliChainProvider, genesis: [u8; 32]) -> bool {
	let Ok(connection) = provider.connect(genesis).await else {
		return false;
	};
	let first =
		tokio::time::timeout(std::time::Duration::from_secs(5), connection.responses().next())
			.await;
	matches!(first, Ok(Some(frame)) if frame == "open")
}

/// Over RPC the relay reaches its own node, neither People's nor the light
/// client, so a product reading the relay gets the relay's state.
#[tokio::test]
async fn the_relay_reaches_its_own_rpc_node() {
	let relay_ws = serve_one_frame_per_connection().await;
	let network = build_network_with_people_at(UNREACHABLE_PEOPLE)
		.with_chain_edit("Relay", |chain| chain["rpc"] = serde_json::json!([relay_ws]));
	let relay = network.descriptor().relay().expect("the default network has a relay").genesis();
	let provider = CliChainProvider::new(&network);

	assert!(
		reaches_loopback_server(&provider, relay).await,
		"a relay answered by People would hand a product another chain's state"
	);
}

/// A chain the stack lists in a role the CLI has no use for, such as a
/// product's own `Web3Storage` chain, reaches its own node. Answered by People
/// instead, the product would read and broadcast to the wrong chain with no
/// error.
#[tokio::test]
async fn a_chain_in_another_role_reaches_its_own_rpc_node() {
	const WEB3_STORAGE: [u8; 32] = [0x22; 32];
	let web3_storage_ws = serve_one_frame_per_connection().await;
	let network = build_network_with_people_at(UNREACHABLE_PEOPLE).with_edit(|descriptor| {
		let chains = descriptor["chains"].as_array_mut().expect("chains is not an array");
		chains.push(serde_json::json!({
			"role": "Web3Storage",
			"paraId": 4000,
			"genesisHash": format!("0x{}", hex::encode(WEB3_STORAGE)),
			"rpc": [web3_storage_ws],
		}));
	});
	let provider = CliChainProvider::new(&network);

	assert!(
		reaches_loopback_server(&provider, WEB3_STORAGE).await,
		"a chain answered by People would hand a product another chain's state"
	);
}

const PARACHAIN: [u8; 32] = [0x11; 32];

fn lifecycle(phase: ChainPhase, health: ChainHealth) -> ChainLifecycle {
	ChainLifecycle { phase, peers: 1, health }
}

/// `updates`, then nothing more while the chain keeps running.
fn then_quiet(updates: Vec<ChainLifecycle>) -> impl Stream<Item = ChainLifecycle> {
	stream::iter(updates).chain(stream::pending())
}

/// What `synced_or_stalled` has decided for `PARACHAIN` once the updates are
/// delivered and nothing else changes, or `None` while it still waits.
fn decided(
	chain: impl Stream<Item = ChainLifecycle>,
	relay: Vec<ChainLifecycle>,
) -> Option<Result<(), ProviderError>> {
	use futures::FutureExt;

	synced_or_stalled(PARACHAIN, chain, then_quiet(relay).fuse()).now_or_never()
}

/// Only the chain's own phase lets the first request through. Its relay being
/// synced does not mean the parachain can answer yet.
#[test]
fn a_synced_relay_does_not_release_its_parachain() {
	let connecting = lifecycle(ChainPhase::Connecting, ChainHealth::Ok);
	let ready = lifecycle(ChainPhase::Ready, ChainHealth::Ok);

	assert_eq!(
		[
			decided(then_quiet(vec![connecting]), vec![ready]),
			decided(then_quiet(vec![connecting, ready]), vec![]),
		],
		[None, Some(Ok(()))]
	);
}

/// A chain the light client stopped running will never be `Ready`, however
/// healthy its relay is.
#[test]
fn a_chain_that_stops_ends_the_wait() {
	let decided = decided(
		stream::iter(vec![lifecycle(ChainPhase::Connecting, ChainHealth::Ok)]),
		vec![lifecycle(ChainPhase::Ready, ChainHealth::Ok)],
	);

	assert_eq!(decided, Some(Err(ProviderError::NotRunning { genesis: PARACHAIN })));
}

/// A parachain reports a stall only from its own peers, so it looks healthy
/// while its relay has stopped syncing, and would be waited on forever.
#[test]
fn a_stalled_relay_fails_the_wait() {
	let stalled = ChainHealth::Stalled { reason: StallReason::NoProgress };

	let decided = decided(
		then_quiet(vec![lifecycle(ChainPhase::Connecting, ChainHealth::Ok)]),
		vec![lifecycle(ChainPhase::Syncing { at: 1, target: 9 }, stalled)],
	);

	assert_eq!(
		decided,
		Some(Err(ProviderError::Host {
			reason: format!(
				"the light client stalled on the relay of chain 0x{}: its warp sync stopped \
				 advancing",
				"11".repeat(32)
			),
		}))
	);
}

/// Ignored by default; needs network access to paseo-next-v2's chains. The
/// light client syncs from its bundled checkpoint first, so it runs longer.
///
/// ```sh
/// cargo test -p truapi-host-cli --bin truapi-host reaches_paseo -- --ignored --nocapture
/// ```
#[tokio::test]
#[ignore = "needs network access to the preset's chains"]
async fn rpc_reaches_paseo_next_v2() {
	reach_paseo_next_v2(ChainBackend::Rpc).await;
}

/// Also checks that a client is handed out only once its chain is synced,
/// which a fast sync would otherwise hide.
#[tokio::test]
#[ignore = "needs network access to the preset's chains"]
async fn the_light_client_reaches_paseo_next_v2() {
	let network = Network::PaseoNextV2.bundled_stack(ChainBackend::LightClient);
	CliChainProvider::new(&network)
		.rpc_client(network.genesis().asset_hub)
		.await
		.expect("connect to Asset Hub");
	let light = network.light_client().expect("the stack runs on the light client");
	let state = light
		.provider()
		.lifecycle(network.genesis().asset_hub)
		.expect("Asset Hub is running")
		.next()
		.await;
	assert_eq!(state.map(|state| state.phase), Some(ChainPhase::Ready));

	reach_paseo_next_v2(ChainBackend::LightClient).await;
}

/// pcf-devnet is in no bundled catalog, so this runs only on the specs its
/// descriptor names. Its Asset Hub spec lists one bootnode, so allow minutes.
#[tokio::test]
#[ignore = "needs network access to pcf-devnet's chains"]
async fn the_light_client_reaches_a_stack_outside_the_catalog() {
	let network = Network::PcfDevnet.bundled_stack(ChainBackend::LightClient);
	let client = CliChainProvider::new(&network)
		.rpc_client(network.genesis().asset_hub)
		.await
		.expect("connect to Asset Hub");
	let genesis: String = client
		.request("chainSpec_v1_genesisHash", subxt_rpcs::rpc_params![])
		.await
		.expect("Asset Hub answers");
	assert_eq!(genesis, format!("0x{}", hex::encode(network.genesis().asset_hub)));
}

/// Every consumer this provider serves reaches its own chain on `backend`, and
/// a closed connection is replaced.
async fn reach_paseo_next_v2(backend: ChainBackend) {
	use subxt_rpcs::client::rpc_params;

	use truapi::{BlobSource, SourceError};

	use crate::{bulletin_lookup::BitswapRpc, dotns_read::AssetHubReader};

	let network = Network::PaseoNextV2.bundled_stack(backend);
	let provider = Arc::new(CliChainProvider::new(&network));
	let reported_genesis = async |genesis: [u8; 32]| -> String {
		let rpc = provider.rpc_client(genesis).await.expect("connect");
		rpc.request("chainSpec_v1_genesisHash", rpc_params![])
			.await
			.expect("genesis hash")
	};

	for genesis in
		[network.genesis().people, network.genesis().asset_hub, network.genesis().bulletin]
	{
		assert_eq!(reported_genesis(genesis).await, format!("0x{}", hex::encode(genesis)));
	}
	provider
		.connect(network.genesis().people)
		.await
		.expect("connect to People")
		.close();
	assert_eq!(
		reported_genesis(network.genesis().people).await,
		format!("0x{}", hex::encode(network.genesis().people)),
		"a new People connection replaces the closed one"
	);

	let mut reader = AssetHubReader::connect(&network).await.expect("connect to Asset Hub");
	assert!(reader.timestamp_secs().await.expect("Asset Hub time") > 0);
	assert!(reader.dotns_identity(&[0x11; 32]).await.expect("dotNS read").is_none());

	// A light client may have no Bulletin peers yet, so a transient failure is
	// asked again, as a preimage lookup does.
	let bitswap = BitswapRpc::new(Arc::clone(&provider), network.genesis().bulletin);
	let unstored = truapi::BulletinCid::from([0x22; 32]);
	for _ in 0..10 {
		match bitswap.get(&unstored).await {
			Ok(None) => return,
			Ok(Some(_)) => panic!("nobody stored {unstored}"),
			Err(SourceError::Transient(reason)) => {
				eprintln!("bitswap_v1_get: {reason}; asking again");
				tokio::time::sleep(std::time::Duration::from_secs(6)).await;
			},
			Err(SourceError::Permanent(reason)) => panic!("{reason}"),
		}
	}
	panic!("Bulletin never answered bitswap_v1_get");
}
