use super::*;
use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::{sync::Notify, task::JoinHandle};
use tokio_tungstenite::{client_async, tungstenite::client::IntoClientRequest};
use truapi::Spawner;

use crate::chain::ChainBackend;

struct UnusedRuntimeFactory;

impl ProductRuntimeFactory for UnusedRuntimeFactory {
	fn product_runtime(
		&self,
		_product: ProductContext,
		_sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		panic!("HTTP requests and rejected handshakes must not create a product runtime")
	}
}

#[derive(Default)]
struct PendingRuntime {
	dispatch_started: Notify,
	second_dispatch_finished: Notify,
	dispatch_cancelled: Arc<AtomicBool>,
	dispose_calls: AtomicUsize,
}

struct DispatchCancellation(Arc<AtomicBool>);

impl Drop for DispatchCancellation {
	fn drop(&mut self) {
		self.0.store(true, Ordering::SeqCst);
	}
}

#[async_trait::async_trait]
impl ConnectionRuntime for PendingRuntime {
	async fn receive_frame(&self, frame: Vec<u8>) -> Result<(), ProductRuntimeError> {
		if frame != [0] {
			self.second_dispatch_finished.notify_one();
			return Ok(());
		}
		let _cancellation = DispatchCancellation(self.dispatch_cancelled.clone());
		self.dispatch_started.notify_one();
		std::future::pending().await
	}

	fn dispose(&self) {
		self.dispose_calls.fetch_add(1, Ordering::SeqCst);
	}
}

async fn start_tcp_server(
	runtime: Arc<dyn ProductRuntimeFactory>,
) -> Result<(SocketAddr, JoinHandle<Result<()>>)> {
	start_tcp_server_with(runtime, None).await
}

async fn start_tcp_server_with(
	runtime: Arc<dyn ProductRuntimeFactory>,
	surface: Option<Arc<ChatSurface>>,
) -> Result<(SocketAddr, JoinHandle<Result<()>>)> {
	let listener = TcpListener::bind("127.0.0.1:0").await?;
	let address = listener.local_addr()?;
	let endpoint = format!("ws://{address}");
	let product = selection("localhost:3000");
	let container = tempfile::NamedTempFile::new()?;
	std::fs::write(container.path(), "installSandbox();")?;
	let server = tokio::spawn(async move {
		let (stream, _) = listener.accept().await?;
		serve_tcp_connection(runtime, product, stream, &endpoint, container.path(), surface).await
	});
	Ok((address, server))
}

/// The default network's stack.
fn stack() -> Stack {
	crate::network::Network::default().bundled_stack(ChainBackend::Rpc).core_stack()
}

/// An App selection on [`stack`].
fn selection(product_id: &str) -> Arc<ProductSelection> {
	ProductSelection::new(ProductId::for_test(product_id), ExecutableKind::App, &stack())
		.expect("the stack serves the product")
}

fn signing_runtime() -> Result<Arc<dyn ProductRuntimeFactory>> {
	let executor = tokio::runtime::Builder::new_current_thread().build()?;
	let spawner = Spawner::new(executor.handle().clone());
	executor.shutdown_background();
	Ok(signing_host(spawner, None)?)
}

fn signing_host(
	spawner: Spawner,
	chat: Option<Arc<dyn truapi::platform::ChatPlatform>>,
) -> Result<Arc<HostRuntime<SigningHost>>> {
	let network = crate::network::Network::default().bundled_stack(ChainBackend::Rpc);
	let platform = crate::platform::CliPlatform::new(
		&network,
		None,
		crate::platform::ApprovalPolicy::AutoAccept,
		None,
	);
	let config = truapi::platform::SigningHostConfig::new(
		truapi::platform::HostInfo {
			name: "Frame server test".into(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Cli,
		},
		truapi::platform::PlatformInfo { kind: Some("test".into()), version: None },
		network.core_stack(),
	)?;
	Ok(Arc::new(HostRuntime::<SigningHost>::with_chat_platform(platform, config, spawner, chat)))
}

#[test]
fn the_peer_and_origin_policy_requires_both_tcp_signals_to_be_local() -> Result<()> {
	let loopback = ConnectionPeer::Tcp("127.0.0.1:3000".parse()?);
	let remote = ConnectionPeer::Tcp("192.0.2.1:3000".parse()?);
	let expected = [
		(ConnectionPeer::LocalSocket, None, true),
		(ConnectionPeer::LocalSocket, Some("http://localhost:3000"), true),
		(ConnectionPeer::LocalSocket, Some("https://evil.example"), false),
		(loopback, None, true),
		(loopback, Some("http://LocalHost:3000"), true),
		(loopback, Some("http://127.0.0.2:3000"), true),
		(loopback, Some("http://[::1]:5173"), true),
		(loopback, Some("https://evil.example"), false),
		(loopback, Some("http://localhost.evil.example"), false),
		(loopback, Some("http://rebind.evil.example"), false),
		(loopback, Some("null"), false),
		(loopback, Some("file://"), false),
		(remote, None, false),
		(remote, Some("http://localhost:3000"), false),
		(remote, Some("https://evil.example"), false),
	];
	let actual = expected.map(|(peer, origin, _)| (peer, origin, connection_allowed(peer, origin)));

	assert_eq!(actual, expected);
	Ok(())
}

#[test]
fn a_request_head_is_classified_by_its_upgrade_header() {
	let upgrade =
		b"GET / HTTP/1.1\r\nHost: x\r\nUpgrade: WebSocket\r\nOrigin: http://localhost:3000";
	assert!(is_websocket_upgrade(upgrade));
	assert_eq!(request_path(upgrade).as_deref(), Some("/"));

	let script = b"GET /bootstrap.js?v=2 HTTP/1.1\r\nHost: 127.0.0.1:9955";
	assert!(!is_websocket_upgrade(script));
	assert_eq!(request_path(script).as_deref(), Some("/bootstrap.js"));
}

/// The bridge and the frame socket share one port, so a plain GET must be
/// answered as HTTP, and the script must name the endpoint to dial.
#[tokio::test]
async fn the_bridge_script_is_served_beside_the_frame_socket() -> Result<()> {
	use tokio::io::{AsyncReadExt, AsyncWriteExt};

	async fn fetch_as(
		peer: ConnectionPeer,
		target: &str,
		endpoint: &str,
		asset_present: bool,
	) -> Result<String> {
		let listener = TcpListener::bind("127.0.0.1:0").await?;
		let address = listener.local_addr()?;
		let endpoint = endpoint.to_string();
		let container = tempfile::NamedTempFile::new()?;
		std::fs::write(container.path(), "installSandbox();")?;
		if !asset_present {
			std::fs::remove_file(container.path())?;
		}
		let server = tokio::spawn(async move {
			let (mut stream, _) = listener.accept().await?;
			let request = read_request_head(&mut stream).await?;
			assert!(!is_websocket_upgrade(request.head()));
			serve_http(&mut stream, peer, request.head(), &endpoint, container.path(), None).await
		});

		let mut client = TcpStream::connect(address).await?;
		client
			.write_all(format!("GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
			.await?;
		let mut response = String::new();
		client.read_to_string(&mut response).await?;
		server.await??;
		Ok(response)
	}

	// The listener is loopback, so the peer a route sees is what the
	// server was told, which is the one line of policy under test here.
	async fn fetch(target: &str, endpoint: &str, asset_present: bool) -> Result<String> {
		let loopback = ConnectionPeer::Tcp("127.0.0.1:3000".parse()?);
		fetch_as(loopback, target, endpoint, asset_present).await
	}

	let endpoint = "ws://127.0.0.1:9955";
	let remote = ConnectionPeer::Tcp("192.0.2.1:3000".parse()?);
	let refused = fetch_as(remote, bootstrap::PATH, endpoint, true).await?;
	assert!(refused.starts_with("HTTP/1.1 403 Forbidden"), "{refused}");
	assert!(!refused.contains("installSandbox"), "{refused}");

	let script = fetch(bootstrap::PATH, endpoint, true).await?;
	assert!(script.starts_with("HTTP/1.1 200 OK"), "{script}");
	assert!(script.contains("application/javascript"));
	assert!(
		script.contains(&format!(r#"window.__truapi_localhost = {{ url: "{endpoint}" }};"#)),
		"{script}"
	);
	assert!(script.ends_with("\ninstallSandbox();"));

	let missing = fetch("/nope", endpoint, true).await?;
	assert!(missing.starts_with("HTTP/1.1 404 Not Found"), "{missing}");
	let missing_asset = fetch(bootstrap::PATH, endpoint, false).await?;
	assert!(missing_asset.starts_with("HTTP/1.1 500 Internal Server Error"), "{missing_asset}");
	assert!(missing_asset.contains("reinstall truapi-host"), "{missing_asset}");
	Ok(())
}

#[tokio::test]
async fn the_tcp_server_routes_the_bridge_script() -> Result<()> {
	let (address, server) = start_tcp_server(Arc::new(UnusedRuntimeFactory)).await?;
	let mut client = TcpStream::connect(address).await?;
	client
		.write_all(
			format!(
				"GET {} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n",
				bootstrap::PATH
			)
			.as_bytes(),
		)
		.await?;

	let mut response = String::new();
	client.read_to_string(&mut response).await?;
	server.await??;

	assert!(response.starts_with("HTTP/1.1 200 OK\r\n"), "{response}");
	assert!(
		response.contains(&format!(r#"window.__truapi_localhost = {{ url: "ws://{address}" }};"#)),
		"{response}"
	);
	Ok(())
}

/// A partial head must yield until more bytes arrive. Peeking the same
/// unread bytes in a loop monopolizes a current-thread executor, so the
/// client task can never send the second fragment.
#[tokio::test(flavor = "current_thread")]
async fn fragmented_request_heads_do_not_starve_the_executor() -> Result<()> {
	let listener = TcpListener::bind("127.0.0.1:0").await?;
	let address = listener.local_addr()?;
	let mut client = TcpStream::connect(address).await?;
	let (server_stream, _) = listener.accept().await?;
	client.write_all(b"GET /boot").await?;
	let product = selection("localhost:3000");
	let endpoint = format!("ws://{address}");

	let client_exchange = async move {
		tokio::time::sleep(Duration::from_millis(10)).await;
		client.write_all(b"strap.js HTTP/1.1\r\nHost: localhost\r\n\r\n").await?;
		let mut response = String::new();
		client.read_to_string(&mut response).await?;
		anyhow::ensure!(response.starts_with("HTTP/1.1 200 OK\r\n"), response);
		Ok::<(), anyhow::Error>(())
	};
	let container = tempfile::NamedTempFile::new()?;
	std::fs::write(container.path(), "installSandbox();")?;
	let server_exchange = serve_tcp_connection(
		Arc::new(UnusedRuntimeFactory),
		product,
		server_stream,
		&endpoint,
		container.path(),
		None,
	);

	tokio::try_join!(server_exchange, client_exchange)?;
	Ok(())
}

#[tokio::test]
async fn a_loopback_origin_connection_finishes_when_its_client_disconnects() -> Result<()> {
	let (address, server) = start_tcp_server(signing_runtime()?).await?;
	let mut request = format!("ws://{address}/").into_client_request()?;
	request
		.headers_mut()
		.insert(header::ORIGIN, "http://localhost:3000".parse().expect("valid origin"));
	let stream = TcpStream::connect(address).await?;

	let (websocket, response) = client_async(request, stream).await?;
	assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
	drop(websocket);
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	Ok(())
}

#[tokio::test]
async fn disconnect_cancels_pending_dispatch_and_disposes_runtime() -> Result<()> {
	let listener = TcpListener::bind("127.0.0.1:0").await?;
	let address = listener.local_addr()?;
	let runtime = Arc::new(PendingRuntime::default());
	let server_runtime = runtime.clone();
	let product = selection("localhost:3000");
	let product_updates = product.subscribe();
	let server = tokio::spawn(async move {
		let (stream, _) = listener.accept().await?;
		let websocket = accept_async(stream).await?;
		let (outbound_tx, outbound_rx) = mpsc::unbounded_channel();
		let result = drive_connection(
			websocket,
			server_runtime,
			None,
			None,
			product_updates,
			outbound_tx,
			outbound_rx,
		)
		.await;
		drop(product);
		result
	});

	let stream = TcpStream::connect(address).await?;
	let (mut websocket, _) = client_async("ws://localhost/", stream).await?;
	websocket.send(Message::Binary(vec![0])).await?;
	tokio::time::timeout(Duration::from_secs(1), runtime.dispatch_started.notified()).await?;
	websocket.send(Message::Binary(vec![1])).await?;
	tokio::time::timeout(Duration::from_secs(1), runtime.second_dispatch_finished.notified())
		.await?;
	drop(websocket);

	tokio::time::timeout(Duration::from_secs(1), server).await???;
	assert_eq!(
		(
			runtime.dispose_calls.load(Ordering::SeqCst),
			runtime.dispatch_cancelled.load(Ordering::SeqCst),
		),
		(1, true),
	);
	Ok(())
}

#[tokio::test]
async fn a_loopback_tcp_client_may_omit_origin() -> Result<()> {
	let (address, server) = start_tcp_server(signing_runtime()?).await?;
	let request = format!("ws://{address}/").into_client_request()?;
	assert!(!request.headers().contains_key(header::ORIGIN));
	let stream = TcpStream::connect(address).await?;

	let (websocket, response) = client_async(request, stream).await?;
	assert_eq!(response.status(), StatusCode::SWITCHING_PROTOCOLS);
	drop(websocket);
	server.abort();
	assert!(
		server
			.await
			.expect_err("aborted connection task must be cancelled")
			.is_cancelled()
	);
	Ok(())
}

#[tokio::test]
async fn a_non_loopback_origin_cannot_open_the_tcp_websocket() -> Result<()> {
	let (address, server) = start_tcp_server(Arc::new(UnusedRuntimeFactory)).await?;
	let mut request = format!("ws://{address}/").into_client_request()?;
	request
		.headers_mut()
		.insert(header::ORIGIN, "https://evil.example".parse().expect("valid origin"));
	let stream = TcpStream::connect(address).await?;

	let error = client_async(request, stream)
		.await
		.expect_err("a non-loopback browser origin must be rejected");
	let tokio_tungstenite::tungstenite::Error::Http(response) = error else {
		panic!("expected an HTTP handshake rejection, got {error}")
	};
	assert_eq!(response.status(), StatusCode::FORBIDDEN);
	assert!(server.await?.is_err());
	Ok(())
}

/// A selection is the id the stack serves the product under, so the default
/// network's `paseo` stack reads a `dot` name as its own product.
#[test]
fn product_selection_compares_canonical_ids() {
	let product = selection(" Dotli.DOT ");

	assert_eq!(product.current().as_str(), "dotli.paseo");
	assert_eq!(product.select(ProductId::for_test("dotli.paseo"), &stack()), Ok(false));
	assert_eq!(product.select(ProductId::for_test("Other.DOT"), &stack()), Ok(true));
	assert_eq!(product.current().as_str(), "other.paseo");
	assert_eq!(product.select(ProductId::for_test("localhost:3000"), &stack()), Ok(true));
	assert_eq!(product.current().as_str(), "localhost:3000");
	assert_eq!(product.select(ProductId::for_test("LOCALHOST:3000"), &stack()), Ok(false));
}

/// Selecting a product on a TLD the stack does not serve fails and
/// keeps the current selection.
#[test]
fn product_selection_refuses_a_tld_the_stack_does_not_serve() {
	let stack = stack();
	let product = selection("first.dot");
	let tld = stack.tld().to_owned();

	assert_eq!(product.select(ProductId::for_test(&format!("second.{tld}")), &stack), Ok(true));
	let unserved = ProductId::for_test("third.elsewhere");
	assert_eq!(
		product.select(unserved.clone(), &stack),
		Err(truapi::platform::UnservedProduct {
			product_id: unserved,
			stack_tld: tld.clone(),
			served_as: None
		}
		.into())
	);
	assert_eq!(product.current().as_str(), format!("second.{tld}"));
}

#[tokio::test]
async fn changing_product_notifies_connections() -> Result<()> {
	let product = selection("first.dot");
	let mut connection = product.subscribe();

	assert_eq!(product.select(ProductId::for_test("second.paseo"), &stack()), Ok(true));
	connection.changed().await?;
	assert_eq!(connection.borrow().product_id.as_str(), "second.paseo");
	assert_eq!(product.select(ProductId::for_test("SECOND.PASEO"), &stack()), Ok(false));
	assert!(!connection.has_changed()?);
	Ok(())
}

#[tokio::test]
async fn explicit_tcp_listener_reports_the_actual_bound_port() -> Result<()> {
	let server = bind(Some("127.0.0.1:0".parse()?)).await?;

	assert!(server.endpoint().starts_with("ws://127.0.0.1:"));
	assert!(!server.endpoint().ends_with(":0"));
	Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn default_unix_listener_carries_websocket_frames_and_cleans_up() -> Result<()> {
	use tokio::net::UnixStream;

	let server = bind(None).await?;
	let socket_path = server.endpoint().strip_prefix("ws+unix:").expect("Unix endpoint prefix");
	let socket_path = std::path::PathBuf::from(socket_path);
	let socket_directory =
		socket_path.parent().expect("socket has a parent directory").to_path_buf();
	assert!(socket_path.exists());

	let FrameListener::Unix(listener) = &server.listener else {
		panic!("default listener must be Unix");
	};
	let server_exchange = async {
		let (stream, _) = listener.accept().await?;
		let mut websocket = accept_async(stream).await?;
		let message = websocket.next().await.context("client closed before sending")??;
		websocket.send(message).await?;
		Ok::<(), anyhow::Error>(())
	};
	let client_exchange = async {
		let stream = UnixStream::connect(&socket_path).await?;
		let (mut websocket, _) = client_async("ws://localhost/", stream).await?;
		websocket.send(Message::Binary(vec![1, 2, 3, 4])).await?;
		assert_eq!(
			websocket.next().await.context("server did not echo")??,
			Message::Binary(vec![1, 2, 3, 4])
		);
		Ok::<(), anyhow::Error>(())
	};
	tokio::try_join!(server_exchange, client_exchange)?;

	drop(server);
	assert!(!socket_directory.exists());
	Ok(())
}

/// A grant between two products, declared the way a developer declares it.
///
/// `peopl.paseo`'s local product config names `dim2` in `trustedProducts`,
/// exactly as the publisher will read it when the product is deployed. The
/// host applies that config and the grant resolves for the run, which is
/// the only way to exercise a partner flow before either product exists on
/// chain.
///
/// This runs against the real `CliPlatform`, so it also pins the half a stub
/// cannot: the host keys storage off the owner encoded in the key rather
/// than off the product that asked, without which every granted read comes
/// back empty and the grant silently does nothing.
mod cross_product_storage {
	use super::*;
	use crate::product_config::{self, LocalProductConfig};
	use parity_scale_codec::{Decode, Encode};
	use std::sync::Mutex;
	use truapi::{
		frame::{
			MESSAGE_TYPE_REQUEST, MESSAGE_TYPE_RESPONSE, Payload, ProtocolMessage, request_ids,
		},
		v01, v02,
		versioned::local_storage::{
			HostLocalStorageReadError, HostLocalStorageReadRequest, HostLocalStorageReadResponse,
			HostLocalStorageWriteRequest,
		},
	};

	const OWNER: &str = "peopl.paseo";
	const CALLER: &str = "dim2.paseo";
	const KEY: &str = "unwrapped";
	const VALUE: &[u8] = b"the collection state both products describe";

	/// Collects the frames a product runtime answers with.
	#[derive(Default)]
	struct CapturedFrames(Mutex<Vec<Vec<u8>>>);

	impl FrameSink for CapturedFrames {
		fn emit_frame(&self, frame: Vec<u8>) {
			self.0.lock().expect("frame mutex poisoned").push(frame);
		}
	}

	impl CapturedFrames {
		fn take_one(&self) -> Vec<u8> {
			let mut frames = self.0.lock().expect("frame mutex poisoned");
			assert_eq!(frames.len(), 1, "expected exactly one answer");
			frames.remove(0)
		}
	}

	/// The stack the test host runs. Every chain routes to a closed port, so
	/// nothing connects to live Paseo.
	fn closed_port_network() -> crate::network::Stack {
		crate::network::Network::default()
			.bundled_stack(ChainBackend::Rpc)
			.with_rpc("ws://127.0.0.1:1")
	}

	fn host() -> Result<(Arc<crate::platform::CliPlatform>, HostRuntime<SigningHost>)> {
		let network = closed_port_network();
		let asset_hub_genesis = network.genesis().asset_hub;
		let platform = crate::platform::CliPlatform::new(
			&network,
			None,
			crate::platform::ApprovalPolicy::AutoAccept,
			None,
		);
		let config = truapi::platform::SigningHostConfig::new(
			truapi::platform::HostInfo {
				name: "Cross-product storage test".into(),
				icon: None,
				version: None,
				platform: truapi::latest::HostPlatform::Cli,
			},
			truapi::platform::PlatformInfo { kind: Some("test".into()), version: None },
			network.core_stack(),
		)?;
		assert_eq!(
			platform.routed_url(&asset_hub_genesis),
			"ws://127.0.0.1:1",
			"the Asset Hub genesis must route to the closed port, not to live Paseo"
		);
		let executor = tokio::runtime::Builder::new_current_thread().build()?;
		let spawner = Spawner::new(executor.handle().clone());
		executor.shutdown_background();
		Ok((platform.clone(), HostRuntime::<SigningHost>::new(platform, config, spawner)))
	}

	/// Apply `OWNER`'s local product config, `trusted` being the
	/// `trustedProducts` a developer wrote in it.
	async fn apply_config(platform: &crate::platform::CliPlatform, trusted: &str) -> String {
		let config: LocalProductConfig = serde_json::from_str(&format!(
			r#"{{"productName":"{OWNER}","displayName":"Personhood",
                     "trustedProducts":{trusted}}}"#
		))
		.expect("the config parses");
		let now = std::time::SystemTime::now()
			.duration_since(std::time::UNIX_EPOCH)
			.expect("clock is after the epoch")
			.as_secs();
		let run = closed_port_network().core_stack().run();
		let applied = product_config::apply(platform, &run, std::slice::from_ref(&config), now)
			.await
			.expect("the config applies");
		applied.lines.join("\n")
	}

	async fn call(
		runtime: &HostRuntime<SigningHost>,
		product: &str,
		method: &str,
		payload: Vec<u8>,
	) -> Vec<u8> {
		let ids = request_ids(method).expect("the method is in the wire table");
		let frames = Arc::new(CapturedFrames::default());
		let connection = runtime
			.product_runtime(ProductContext::new(ProductId::for_test(product)), frames.clone());
		let frame = ProtocolMessage {
			request_id: "1".to_string(),
			payload: Payload {
				trait_id: ids.trait_id,
				method_id: ids.method_id,
				message_type: MESSAGE_TYPE_REQUEST,
				value: payload,
			},
		}
		.encode();
		connection.receive_frame(frame).await.expect("the host answers the frame");
		let answered = ProtocolMessage::decode(&mut frames.take_one().as_slice())
			.expect("the answer is a protocol message");
		assert_eq!(
			(answered.payload.trait_id, answered.payload.method_id, answered.payload.message_type,),
			(ids.trait_id, ids.method_id, MESSAGE_TYPE_RESPONSE),
			"answered on the wrong discriminant"
		);
		answered.payload.value
	}

	/// Store a value in `OWNER`'s own storage, through `OWNER`'s connection.
	async fn write_owner_value(runtime: &HostRuntime<SigningHost>) {
		let payload = HostLocalStorageWriteRequest::V1(v01::HostLocalStorageWriteRequest {
			key: KEY.to_string(),
			value: VALUE.to_vec(),
		})
		.encode();
		call(runtime, OWNER, "local_storage_write", payload).await;
	}

	/// `CALLER` reads `OWNER`'s storage at `KEY`.
	async fn read_across(
		runtime: &HostRuntime<SigningHost>,
	) -> Result<Option<Vec<u8>>, v02::HostLocalStorageReadError> {
		let payload = HostLocalStorageReadRequest::V2(v02::HostLocalStorageReadRequest {
			product: Some(ProductId::for_test(OWNER)),
			key: KEY.to_string(),
		})
		.encode();
		let answer = call(runtime, CALLER, "local_storage_read", payload).await;
		// `[Result tag][version][body]`: the frame addresses the method, and
		// the payload is the method's own versioned wrapper inside a Result.
		let decoded: Result<
			HostLocalStorageReadResponse,
			truapi::CallError<HostLocalStorageReadError>,
		> = Decode::decode(&mut answer.as_slice()).expect("the answer decodes");
		match decoded {
			Ok(HostLocalStorageReadResponse::V2(v01::HostLocalStorageReadResponse { value })) => {
				Ok(value)
			},
			Ok(other) => panic!("expected a v0.2 answer: {other:?}"),
			Err(truapi::CallError::Domain(HostLocalStorageReadError::V2(error))) => Err(error),
			Err(other) => panic!("unexpected refusal: {other:?}"),
		}
	}

	#[tokio::test]
	async fn a_granted_product_reads_the_granting_products_storage() -> Result<()> {
		let (platform, runtime) = host()?;
		let transcript = apply_config(&platform, r#"{"dim2":["storage"]}"#).await;
		// Nobody should ship believing this grant is published.
		assert_eq!(transcript, "peopl.paseo: dim2 -> [storage]");
		write_owner_value(&runtime).await;
		assert_eq!(read_across(&runtime).await, Ok(Some(VALUE.to_vec())));
		Ok(())
	}

	#[tokio::test]
	async fn an_ungranted_product_is_refused() -> Result<()> {
		let (platform, runtime) = host()?;
		apply_config(&platform, r#"{"stash":["storage"]}"#).await;
		write_owner_value(&runtime).await;
		assert_eq!(
			read_across(&runtime).await,
			Err(v02::HostLocalStorageReadError::AccessNotGranted)
		);
		Ok(())
	}

	#[tokio::test]
	async fn a_product_with_no_config_is_refused_the_same_way() -> Result<()> {
		// An Asset Hub that never answers is refused identically to a
		// config that named someone else: the caller cannot tell "not
		// granted" from "could not look it up".
		let (_platform, runtime) = host()?;
		write_owner_value(&runtime).await;
		assert_eq!(
			read_across(&runtime).await,
			Err(v02::HostLocalStorageReadError::AccessNotGranted)
		);
		Ok(())
	}
}

/// Delegates to a real signing runtime, recording the kind of every
/// connection it is asked to build.
struct KindRecordingFactory {
	inner: Arc<dyn ProductRuntimeFactory>,
	kinds: std::sync::Mutex<Vec<ExecutableKind>>,
}

impl ProductRuntimeFactory for KindRecordingFactory {
	fn product_runtime(&self, product: ProductContext, sink: Arc<dyn FrameSink>) -> ProductRuntime {
		self.kinds.lock().expect("kind mutex poisoned").push(product.execution_kind);
		self.inner.product_runtime(product, sink)
	}

	fn worker_runtime(
		&self,
		execution: &Arc<WorkerExecution>,
		sink: Arc<dyn FrameSink>,
	) -> Result<ProductRuntime, WorkerOpenError> {
		self.kinds.lock().expect("kind mutex poisoned").push(ExecutableKind::Worker);
		self.inner.worker_runtime(execution, sink)
	}
}

/// A dev chat page over an empty store. Keep the store while the page serves.
async fn dev_page(
	worker_bundle: Option<std::path::PathBuf>,
) -> Result<(chat_surface::DevChatStore, Arc<ChatSurface>)> {
	let chat = chat_surface::DevChatStore::open(crate::chat_log::ChatLog::new(
		crate::transcript::Transcript::new(None, "chat"),
	))
	.await?;
	let page = ChatSurface::new(&chat, worker_bundle, ProductId::for_test("localhost:3000"));
	Ok((chat, page))
}

async fn http_get(target: &str, surface: Option<Arc<ChatSurface>>) -> Result<(SocketAddr, String)> {
	let (address, server) = start_tcp_server_with(Arc::new(UnusedRuntimeFactory), surface).await?;
	let mut client = TcpStream::connect(address).await?;
	client
		.write_all(format!("GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
		.await?;
	let mut response = String::new();
	client.read_to_string(&mut response).await?;
	server.await??;
	Ok((address, response))
}

/// Opening `/worker` as a worker is what lets the core serve it Chat. The
/// same path on a host without a surface must stay an ordinary product
/// connection, so `signing-host` and `pairing-host` keep their one kind.
#[tokio::test]
async fn only_a_surface_opens_the_worker_path_as_a_worker() -> Result<()> {
	async fn open_worker_path(surface: Option<Arc<ChatSurface>>) -> Result<Vec<ExecutableKind>> {
		let host = signing_host(Spawner::new(tokio::runtime::Handle::current()), None)?;
		let _session = surface.as_ref().map(|page| page.install(&host)).transpose()?;
		let factory = Arc::new(KindRecordingFactory {
			inner: host,
			kinds: std::sync::Mutex::new(Vec::new()),
		});
		let (address, server) = start_tcp_server_with(factory.clone(), surface.clone()).await?;
		let stream = TcpStream::connect(address).await?;
		let (websocket, _) = client_async(format!("ws://{address}/worker"), stream).await?;
		if let Some(surface) = &surface {
			tokio::time::timeout(Duration::from_secs(1), async {
				while surface.connected_workers() != 1 {
					tokio::task::yield_now().await;
				}
			})
			.await?;
		}
		drop(websocket);
		tokio::time::timeout(Duration::from_secs(1), server).await???;
		if let Some(surface) = &surface {
			assert_eq!(surface.connected_workers(), 0, "a closed worker detaches");
		}
		Ok(factory.kinds.lock().expect("kind mutex poisoned").clone())
	}

	let (_chat, page) = dev_page(None).await?;
	assert_eq!(open_worker_path(Some(page)).await?, vec![ExecutableKind::Worker]);
	assert_eq!(open_worker_path(None).await?, vec![ExecutableKind::App]);
	Ok(())
}

#[tokio::test]
async fn closing_a_worker_cancels_a_blocked_write() -> Result<()> {
	use tokio_tungstenite::{WebSocketStream, tungstenite::protocol::Role};

	let (mut peer, stream) = tokio::io::duplex(64);
	let socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
	let product = selection("localhost:3000");
	let (outbound, frames) = mpsc::unbounded_channel();
	outbound.send(Message::Binary(vec![1; 4096]))?;
	let (close, closed) = watch::channel(false);
	let server = tokio::spawn(drive_connection(
		socket,
		Arc::new(PendingRuntime::default()),
		None,
		Some(WorkerLifetime { closed, retired: CancellationToken::default() }),
		product.subscribe(),
		outbound,
		frames,
	));
	tokio::time::timeout(Duration::from_secs(1), peer.read_u8()).await??;
	close.send_replace(true);
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	Ok(())
}

#[tokio::test]
async fn a_failed_worker_installation_releases_only_the_new_route() -> Result<()> {
	let (chat, page) = dev_page(None).await?;
	let host =
		signing_host(Spawner::new(tokio::runtime::Handle::current()), Some(chat.platform()))?;
	let engine = crate::dev_worker::DevWorkerEngine::new(ProductId::for_test("localhost:3000"));
	assert!(engine.install(&host), "the host already runs another Worker engine");
	assert!(page.install(&host).is_err(), "cannot replace the host's engine");
	assert!(chat.platform().retired().unwrap().is_cancelled(), "the route is released");
	assert!(
		host.hold_worker(&ProductId::for_test("localhost:3000")).is_some(),
		"the other engine survives"
	);
	Ok(())
}

#[tokio::test]
async fn a_stopped_server_leaves_the_replacement_runtime_in_charge() -> Result<()> {
	let (chat, page) = dev_page(None).await?;
	let spawner = Spawner::new(tokio::runtime::Handle::current());
	let host = signing_host(spawner.clone(), Some(chat.platform()))?;
	let serving = page.install(&host)?;
	let platform = chat.platform();
	let retired = platform.retired().unwrap();
	let (_other, duplicate) = dev_page(None).await?;
	assert!(duplicate.install(&host).is_err(), "an owner installs only one store");
	assert!(!retired.is_cancelled(), "the failed duplicate leaves the owner active");
	let next = signing_host(spawner, None)?;
	assert!(next.install_chat_user_actions(chat.store().clone()), "the next host takes over");
	let binding = next.bind_chat_outbox(chat.store());
	assert!(retired.is_cancelled(), "the old page closes on takeover");
	drop(serving);
	assert!(binding.is_current(), "the old server cannot release the next host's outbox");
	assert!(!chat.store().owner_retired().is_cancelled(), "the new owner is live");
	drop(binding);
	next.chat_user_actions().release();
	Ok(())
}

#[tokio::test]
async fn a_worker_loses_its_connection_on_store_takeover() -> Result<()> {
	let (chat, page) = dev_page(None).await?;
	let spawner = Spawner::new(tokio::runtime::Handle::current());
	let host = signing_host(spawner.clone(), Some(chat.platform()))?;
	let _session = page.install(&host)?;
	let (address, server) = start_tcp_server_with(host, Some(page.clone())).await?;
	let stream = TcpStream::connect(address).await?;
	let page_id = page.engine().new_page().await?;
	let (_socket, _) = client_async(format!("ws://{address}/worker?{page_id}"), stream).await?;
	tokio::time::timeout(Duration::from_secs(2), async {
		while page.connected_workers() != 1 {
			tokio::task::yield_now().await;
		}
	})
	.await?;
	let next = signing_host(spawner, None)?;
	assert!(next.install_chat_user_actions(chat.store().clone()), "the next host takes over");
	tokio::time::timeout(Duration::from_secs(2), server).await???;
	assert_eq!(page.connected_workers(), 0);
	Ok(())
}

/// With the page's engine installed, a `/worker` connection serves the
/// core's attempt and holds the Worker. Closing it must end the connection,
/// or the core would hold a Worker no page runs.
#[tokio::test]
async fn a_worker_connection_the_core_tracks_ends_with_its_socket() -> Result<()> {
	use parity_scale_codec::Encode;
	use truapi::{WIRE_CODEC_VERSION, WorkerState, frame, latest, versioned};

	let (chat, page) = dev_page(None).await?;
	let host =
		signing_host(Spawner::new(tokio::runtime::Handle::current()), Some(chat.platform()))?;
	let _session = page.install(&host)?;
	let served = ProductId::for_test("localhost:3000");

	let (address, server) = start_tcp_server_with(host.clone(), Some(page.clone())).await?;
	let stream = TcpStream::connect(address).await?;
	let page_id = page.engine().new_page().await?;
	let url = format!("ws://{address}/worker?{page_id}");
	let (mut websocket, _) = client_async(url, stream).await?;
	tokio::time::timeout(Duration::from_secs(1), async {
		while page.connected_workers() != 1 {
			tokio::task::yield_now().await;
		}
	})
	.await?;
	assert_eq!(host.workers().state(&served), WorkerState::Pending, "the socket holds it");
	let ids = frame::request_ids("system_handshake").expect("known request method");
	let request = versioned::system::HostHandshakeRequest::V1(latest::HostHandshakeRequest {
		codec_version: WIRE_CODEC_VERSION,
	});
	let handshake = frame::ProtocolMessage {
		request_id: "handshake".into(),
		payload: frame::Payload {
			trait_id: ids.trait_id,
			method_id: ids.method_id,
			message_type: frame::MESSAGE_TYPE_REQUEST,
			value: request.encode(),
		},
	};
	websocket.send(Message::Binary(handshake.encode())).await?;
	tokio::time::timeout(Duration::from_secs(1), async {
		while !matches!(host.workers().state(&served), WorkerState::Running { .. }) {
			tokio::task::yield_now().await;
		}
	})
	.await?;

	drop(websocket);
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	assert_eq!(host.workers().state(&served), WorkerState::Idle);
	Ok(())
}

#[tokio::test]
async fn the_worker_bridge_script_dials_the_worker_endpoint() -> Result<()> {
	let (_chat, page) = dev_page(None).await?;
	let (address, script) = http_get(chat_surface::WORKER_BOOTSTRAP_PATH, Some(page)).await?;
	assert!(script.starts_with("HTTP/1.1 200 OK\r\n"), "{script}");
	let prefix = format!(r#"window.__truapi_localhost = {{ url: "ws://{address}/worker?page="#);
	assert!(script.contains(&prefix), "{script}");

	let (_, without) = http_get(chat_surface::WORKER_BOOTSTRAP_PATH, None).await?;
	assert!(without.starts_with("HTTP/1.1 404 Not Found"), "{without}");
	Ok(())
}

#[tokio::test]
async fn the_chat_page_boots_the_worker_only_when_a_bundle_is_configured() -> Result<()> {
	let bundle = tempfile::NamedTempFile::new()?;
	std::fs::write(bundle.path(), "export {};")?;
	let (_configured_chat, configured) = dev_page(Some(bundle.path().to_path_buf())).await?;
	let configured = Some(configured);

	let (_, page) = http_get(chat_surface::PAGE_PATH, configured.clone()).await?;
	assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
	assert!(page.contains("Content-Type: text/html; charset=utf-8"));
	assert!(!page.contains("<!--WORKER_BOOT-->"));
	assert!(page.contains(r#"<script type="module" src="/worker/index.js"></script>"#));
	let (_, served) = http_get(chat_surface::WORKER_BUNDLE_PATH, configured).await?;
	assert!(served.starts_with("HTTP/1.1 200 OK\r\n"), "{served}");
	assert!(served.ends_with("\r\n\r\nexport {};"), "{served}");

	let (_bare_chat, bare_page) = dev_page(None).await?;
	let (_, bare) = http_get(chat_surface::PAGE_PATH, Some(bare_page.clone())).await?;
	assert!(bare.starts_with("HTTP/1.1 200 OK\r\n"), "{bare}");
	assert!(!bare.contains("<!--WORKER_BOOT-->"));
	assert!(!bare.contains("/worker/index.js\"></script>"));
	let (_, missing) = http_get(chat_surface::WORKER_BUNDLE_PATH, Some(bare_page)).await?;
	assert!(missing.starts_with("HTTP/1.1 404 Not Found"), "{missing}");
	assert!(missing.contains("--worker-bundle"), "{missing}");

	let (_, no_surface) = http_get(chat_surface::PAGE_PATH, None).await?;
	assert!(no_surface.starts_with("HTTP/1.1 404 Not Found"), "{no_surface}");
	Ok(())
}

#[tokio::test]
async fn the_chat_socket_opens_with_a_snapshot() -> Result<()> {
	let (chat, page) = dev_page(None).await?;
	let host =
		signing_host(Spawner::new(tokio::runtime::Handle::current()), Some(chat.platform()))?;
	let _session = page.install(&host)?;
	let (address, server) =
		start_tcp_server_with(Arc::new(UnusedRuntimeFactory), Some(page)).await?;
	let stream = TcpStream::connect(address).await?;
	let (mut websocket, _) = client_async(format!("ws://{address}/chat/ws"), stream).await?;

	let Some(Ok(Message::Text(first))) = websocket.next().await else {
		panic!("the surface speaks first");
	};
	let snapshot: serde_json::Value = serde_json::from_str(&first)?;
	assert_eq!(
		snapshot,
		serde_json::json!({
			"kind": "snapshot",
			"productId": "localhost:3000",
			"peer": "native",
			"worker": {"configured": false, "connected": 0},
			"rooms": [],
			"messages": [],
		})
	);
	drop(websocket);
	tokio::time::timeout(Duration::from_secs(1), server).await???;
	Ok(())
}

/// A sink that records nothing: these tests are about the decorator's
/// delegation, not about what reaches the debugger.
struct SilentSink;

impl DebugSink for SilentSink {
	fn emit(&self, _event: truapi::DebugEvent) {}
}

/// A factory that reports a reset signal and refuses to build runtimes, so a
/// test can observe `connection_reset` forwarding on its own.
struct ResettingFactory {
	tx: watch::Sender<u64>,
}

impl ProductRuntimeFactory for ResettingFactory {
	fn product_runtime(
		&self,
		_product: ProductContext,
		_sink: Arc<dyn FrameSink>,
	) -> ProductRuntime {
		panic!("this test observes connection_reset only")
	}

	fn connection_reset(&self) -> Option<watch::Receiver<u64>> {
		Some(self.tx.subscribe())
	}
}

/// `DebugTappedRuntime` must forward `connection_reset`, not fall back to the
/// trait default. Returning `None` would leave product connections alive
/// across a session switch that exists to invalidate them, and nothing else
/// in the accept loop would report the omission.
#[tokio::test]
async fn the_debug_tap_forwards_the_connection_reset_signal() -> Result<()> {
	let (tx, _keepalive) = watch::channel(0u64);
	let inner: Arc<dyn ProductRuntimeFactory> = Arc::new(ResettingFactory { tx: tx.clone() });
	let tapped = DebugTappedRuntime::new(inner, Arc::new(SilentSink));

	let mut reset = tapped.connection_reset().context("the tap dropped the reset signal")?;
	tx.send(7)?;
	reset.changed().await?;
	assert_eq!(*reset.borrow_and_update(), 7);
	Ok(())
}

/// A factory with no reset signal must stay that way through the decorator:
/// forwarding is delegation, not fabrication.
#[test]
fn the_debug_tap_reports_no_reset_signal_when_the_inner_factory_has_none() {
	let tapped = DebugTappedRuntime::new(Arc::new(UnusedRuntimeFactory), Arc::new(SilentSink));
	assert!(tapped.connection_reset().is_none());
}

/// Frame sink for the runtimes the tests below build and dispose.
struct DiscardingFrameSink;

impl FrameSink for DiscardingFrameSink {
	fn emit_frame(&self, _frame: Vec<u8>) {}
}

/// Records what actually reached the debugger, so the tap is asserted on its
/// effect rather than on the wiring call not panicking.
#[derive(Default)]
struct RecordingDebugSink {
	frames: std::sync::Mutex<Vec<(String, truapi::FrameDirection, Vec<u8>)>>,
}

impl DebugSink for RecordingDebugSink {
	fn emit(&self, event: truapi::DebugEvent) {
		// `DebugEvent` is `#[non_exhaustive]` so host-internal events can be
		// added without a break; a tap that only wants frames ignores the rest.
		if let truapi::DebugEvent::Frame { channel_id, dir, bytes } = event {
			self.frames.lock().expect("recording debug sink mutex poisoned").push((
				channel_id.0,
				dir,
				bytes,
			));
		}
	}
}

impl RecordingDebugSink {
	fn taken(&self) -> Vec<(String, truapi::FrameDirection, Vec<u8>)> {
		self.frames.lock().expect("recording debug sink mutex poisoned").clone()
	}
}

fn tapped_product(tapped: &Arc<DebugTappedRuntime>, product_id: &str) -> ProductRuntime {
	let product =
		ProductContext::new_with_execution(ProductId::for_test(product_id), ExecutableKind::App);
	tapped.product_runtime(product, Arc::new(DiscardingFrameSink))
}

/// The decorator builds its runtime through the wrapped factory, and the
/// frames that runtime receives reach the sink under the channel id the
/// decorator minted. Asserting only that the wiring call returns leaves the
/// feature itself - that anything arrives at all - uncovered.
///
/// Arbitrary bytes are enough: the inbound tap fires before decode, so this
/// does not depend on a well-formed `ProtocolMessage`.
#[tokio::test]
async fn the_debug_tap_streams_received_frames_to_the_sink() -> Result<()> {
	let sink = Arc::new(RecordingDebugSink::default());
	let tapped = DebugTappedRuntime::new(signing_runtime()?, sink.clone());
	let runtime = tapped_product(&tapped, "localhost:3000");

	let frame = vec![0xde, 0xad, 0xbe, 0xef];
	let _ = runtime.receive_frame(frame.clone()).await;
	runtime.dispose();

	assert_eq!(
		sink.taken(),
		vec![("localhost:3000#0".to_string(), truapi::FrameDirection::In, frame)]
	);
	Ok(())
}

/// Request ids are minted per connection (`p:1`, `p:2`, ...), and §4 keys a
/// trace on `(channelId, requestId)`. Two peers under one host - a browser
/// page alongside the script runner, or a reload overlapping its predecessor -
/// therefore collide unless the channel ids differ.
#[tokio::test]
async fn concurrent_connections_get_their_own_channel_ids() -> Result<()> {
	let sink = Arc::new(RecordingDebugSink::default());
	let tapped = DebugTappedRuntime::new(signing_runtime()?, sink.clone());

	let first = tapped_product(&tapped, "localhost:3000");
	let second = tapped_product(&tapped, "localhost:3000");
	let _ = first.receive_frame(vec![1]).await;
	let _ = second.receive_frame(vec![2]).await;
	first.dispose();
	second.dispose();

	let channels: Vec<String> = sink.taken().into_iter().map(|(id, _, _)| id).collect();
	assert_eq!(channels, vec!["localhost:3000#0", "localhost:3000#1"]);
	Ok(())
}
