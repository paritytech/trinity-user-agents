//! Dispatches product calls without blocking the interpreter on an outstanding request.

use super::{EVENTS_LIMIT, Event, Inbox, QUEUE_BYTES, reserve};
use crate::{BackgroundTask, ProductRuntime, ProductRuntimeError, Spawner};
use futures::{StreamExt, stream::FuturesUnordered};
use std::sync::Arc;
use tokio::sync::{
	OwnedSemaphorePermit, Semaphore,
	mpsc::{self, error::TrySendError},
};

/// A bounded queue of frames sent by the JavaScript SDK.
pub struct Outbound {
	sender: mpsc::Sender<Frame>,
	budget: Arc<Semaphore>,
}

struct Frame {
	bytes: Vec<u8>,
	permit: OwnedSemaphorePermit,
}

impl Outbound {
	/// Reserve the frame's bytes until dispatch completes, or reject it without blocking.
	pub fn send(&self, bytes: Vec<u8>) -> Result<(), ProductRuntimeError> {
		let permit = reserve(&self.budget, bytes.len()).ok_or(ProductRuntimeError::BufferFull)?;
		self.sender.try_send(Frame { bytes, permit }).map_err(|error| match error {
			TrySendError::Full(_) => ProductRuntimeError::BufferFull,
			TrySendError::Closed(_) => ProductRuntimeError::Closed,
		})
	}
}

/// Dispatch frames on the native host's executor until this worker is dropped.
///
/// A dispatch failure ends the connection and wakes the interpreter.
pub fn start(
	product: ProductRuntime,
	inbox: Arc<Inbox>,
	spawner: &Spawner,
) -> (Outbound, BackgroundTask) {
	let (sender, mut frames) = mpsc::channel::<Frame>(EVENTS_LIMIT);
	let task = spawner.create_task(async move {
		let mut calls = FuturesUnordered::new();
		loop {
			tokio::select! {
				biased;
				Some(result) = calls.next(), if !calls.is_empty() => {
					if let Err(error) = result {
						inbox.push(Event::Failed(error));
						return;
					}
				}
				next = frames.recv(), if calls.len() < EVENTS_LIMIT => {
					let Some(Frame { bytes, permit }) = next else { return };
					let product = &product;
					calls.push(async move {
						let _permit = permit;
						product.receive_frame(bytes).await
					});
				}
			}
		}
	});
	(Outbound { sender, budget: Arc::new(Semaphore::new(QUEUE_BYTES)) }, task)
}
