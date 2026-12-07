//! Private HOP transport. Unlike the chain provider, a HOP dial must not follow redirects.

use std::sync::{
	Arc, Mutex,
	atomic::{AtomicBool, Ordering},
};

use futures::stream::BoxStream;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc};
use tokio_stream::wrappers::BroadcastStream;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::warn;
use truapi::{
	latest::GenericError,
	platform::{JsonRpcConnection, ensure_allowed_hop_endpoint},
};

const MAX_HOP_CONNECTIONS: usize = 8;
const INBOUND_CHANNEL_CAPACITY: usize = 1024;

pub(super) struct HopRelays {
	bulletin_genesis: [u8; 32],
	endpoints: Vec<String>,
	connections: Arc<Semaphore>,
}

impl HopRelays {
	pub(super) fn new(bulletin_genesis: [u8; 32], endpoints: &[String]) -> Self {
		Self {
			bulletin_genesis,
			endpoints: endpoints.to_vec(),
			connections: Arc::new(Semaphore::new(MAX_HOP_CONNECTIONS)),
		}
	}

	pub(super) fn endpoints(&self, bulletin_genesis: [u8; 32]) -> &[String] {
		if bulletin_genesis == self.bulletin_genesis { &self.endpoints } else { &[] }
	}

	pub(super) async fn connect(
		&self,
		bulletin_genesis: [u8; 32],
		endpoint: &str,
	) -> Result<Box<dyn JsonRpcConnection>, GenericError> {
		ensure_allowed_hop_endpoint(endpoint, self.endpoints(bulletin_genesis))?;
		let permit = self.connections.clone().try_acquire_owned().map_err(|_| GenericError {
			reason: "All Bulletin relay connections are in use".into(),
		})?;
		let connection = HopConnection::connect(endpoint, permit).await?;
		Ok(Box::new(connection))
	}
}

struct HopConnection {
	outbound: mpsc::Sender<Message>,
	state: Arc<ConnectionState>,
	/// Receiver created before the reader task starts. The first response
	/// stream takes it so an immediate RPC response cannot race subscription
	/// setup and disappear while the broadcast channel has no receivers.
	initial_inbound: Mutex<Option<broadcast::Receiver<String>>>,
}

struct ConnectionState {
	inbound: Mutex<Option<broadcast::Sender<String>>>,
	closed: AtomicBool,
	tasks: Mutex<Vec<tokio::task::AbortHandle>>,
	hop_permit: Mutex<Option<OwnedSemaphorePermit>>,
}

impl ConnectionState {
	fn register_task(&self, task: tokio::task::AbortHandle) {
		let mut tasks = self.tasks.lock().expect("websocket task mutex poisoned");
		if self.closed.load(Ordering::Acquire) {
			task.abort();
		} else {
			tasks.push(task);
		}
	}

	fn close(&self) {
		if self.closed.swap(true, Ordering::AcqRel) {
			return;
		}
		for task in self.tasks.lock().expect("websocket task mutex poisoned").drain(..) {
			task.abort();
		}
		self.inbound.lock().expect("websocket inbound mutex poisoned").take();
		self.hop_permit.lock().expect("HOP lease mutex poisoned").take();
	}
}

impl HopConnection {
	async fn connect(url: &str, hop_permit: OwnedSemaphorePermit) -> Result<Self, GenericError> {
		let (stream, _response) = connect_async(url)
			.await
			.map_err(|_| GenericError { reason: "Bulletin relay connection failed".into() })?;
		let (mut write, mut read) = stream.split();
		let (outbound_tx, mut outbound_rx) = mpsc::channel::<Message>(INBOUND_CHANNEL_CAPACITY);
		let (inbound, initial_inbound) = broadcast::channel(INBOUND_CHANNEL_CAPACITY);
		let state = Arc::new(ConnectionState {
			inbound: Mutex::new(Some(inbound)),
			closed: AtomicBool::new(false),
			tasks: Mutex::new(Vec::with_capacity(2)),
			hop_permit: Mutex::new(Some(hop_permit)),
		});

		let writer_state = state.clone();
		let writer = tokio::spawn(async move {
			while let Some(message) = outbound_rx.recv().await {
				if write.send(message).await.is_err() {
					break;
				}
			}
			writer_state.close();
		});
		state.register_task(writer.abort_handle());

		let reader_state = state.clone();
		let reader = tokio::spawn(async move {
			while let Some(message) = read.next().await {
				let response = match message {
					Ok(Message::Text(text)) => Some(text),
					Ok(Message::Binary(bytes)) => String::from_utf8(bytes).ok(),
					Ok(Message::Close(_)) | Err(_) => break,
					Ok(_) => None,
				};
				if let Some(response) = response &&
					let Some(inbound) = reader_state
						.inbound
						.lock()
						.expect("websocket inbound mutex poisoned")
						.as_ref()
				{
					let _ = inbound.send(response);
				}
			}
			reader_state.close();
		});
		state.register_task(reader.abort_handle());

		Ok(Self {
			outbound: outbound_tx,
			state,
			initial_inbound: Mutex::new(Some(initial_inbound)),
		})
	}
}

impl JsonRpcConnection for HopConnection {
	fn send(&self, request: String) {
		if self.state.closed.load(Ordering::Acquire) {
			return;
		}
		if self.outbound.try_send(Message::Text(request)).is_err() {
			self.close();
		}
	}

	fn responses(&self) -> BoxStream<'static, String> {
		let receiver = self
			.initial_inbound
			.lock()
			.expect("initial relay response receiver mutex poisoned")
			.take()
			.or_else(|| {
				self.state
					.inbound
					.lock()
					.expect("websocket inbound mutex poisoned")
					.as_ref()
					.map(broadcast::Sender::subscribe)
			});
		let Some(receiver) = receiver else {
			return futures::stream::empty().boxed();
		};
		BroadcastStream::new(receiver)
			.filter_map(|item| async move {
				match item {
					Ok(response) => Some(response),
					Err(tokio_stream::wrappers::errors::BroadcastStreamRecvError::Lagged(
						dropped,
					)) => {
						warn!(dropped, "relay response subscriber lagged");
						None
					},
				}
			})
			.boxed()
	}

	fn close(&self) {
		self.state.close();
	}
}

impl Drop for HopConnection {
	fn drop(&mut self) {
		self.close();
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use futures::FutureExt;

	#[test]
	fn closing_rpc_ends_responses_and_releases_hop_capacity() {
		let capacity = Arc::new(Semaphore::new(1));
		let permit = capacity.clone().try_acquire_owned().unwrap();
		let (outbound, mut outbound_rx) = mpsc::channel(1);
		let (inbound, initial_inbound) = broadcast::channel(INBOUND_CHANNEL_CAPACITY);
		let connection = HopConnection {
			outbound,
			state: Arc::new(ConnectionState {
				inbound: Mutex::new(Some(inbound)),
				closed: AtomicBool::new(false),
				tasks: Mutex::new(Vec::new()),
				hop_permit: Mutex::new(Some(permit)),
			}),
			initial_inbound: Mutex::new(Some(initial_inbound)),
		};
		let mut responses = connection.responses();
		assert!(capacity.clone().try_acquire_owned().is_err());
		connection.close();
		assert!(capacity.try_acquire_owned().is_ok());
		assert_eq!(
			responses.next().now_or_never(),
			Some(None),
			"close must end an already-taken response stream immediately"
		);
		connection.send("must not be sent after close".to_string());
		assert!(outbound_rx.try_recv().is_err());
	}
}
