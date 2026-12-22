//! Describes the frames a script and the core exchange, one line each, for the device's
//! log. A line names the method, the leg and the outcome, with the reason of a failure
//! that has one, and never the payload.

use core::fmt;

use parity_scale_codec::Decode;
use truapi::CallError;

use crate::{
	ProductId,
	frame::{
		MESSAGE_TYPE_CANCEL, MESSAGE_TYPE_INTERRUPT, MESSAGE_TYPE_RECEIVE, MESSAGE_TYPE_REQUEST,
		MESSAGE_TYPE_RESPONSE, MESSAGE_TYPE_START, MESSAGE_TYPE_STOP, PROTOCOL_ERROR_KEY, Payload,
		ProtocolMessage, VersionedProtocolError,
	},
	generated::wire_table::{WIRE_TABLE, WireEntry, WireKind},
	logging::HostText,
	markers,
};

/// Which way a frame travels.
#[derive(derive_more::Display)]
pub enum Direction {
	#[display("script to core")]
	ToCore,
	#[display("core to script")]
	ToScript,
}

/// Log `frame` of `product`'s worker.
pub fn log(direction: Direction, product: &ProductId, frame: &[u8]) {
	tracing::debug!(
		target: markers::WORKER_SCRIPT_FRAME.target,
		%product,
		"{direction}: {}",
		FrameLine(frame)
	);
}

/// One frame as a log line.
struct FrameLine<'a>(&'a [u8]);

impl fmt::Display for FrameLine<'_> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let Ok(message) = ProtocolMessage::decode(&mut &*self.0) else {
			return write!(f, "a frame that does not decode, {} bytes", self.0.len());
		};
		let payload = &message.payload;
		match method(payload) {
			Some(method) => write!(f, "{} {}", method.method, leg(method, payload))?,
			None if (payload.trait_id, payload.method_id) == PROTOCOL_ERROR_KEY => {
				match VersionedProtocolError::decode(&mut &*payload.value) {
					Ok(VersionedProtocolError::V1(error)) => write!(f, "protocol error {error:?}")?,
					Err(_) => f.write_str("protocol error")?,
				}
			},
			None => write!(
				f,
				"method {}/{} leg {}",
				payload.trait_id, payload.method_id, payload.message_type
			)?,
		}
		write!(f, " {}, {} bytes", HostText::new(&message.request_id), payload.value.len())
	}
}

/// The method a frame belongs to.
fn method(payload: &Payload) -> Option<&'static WireEntry> {
	WIRE_TABLE.iter().find(|entry| {
		let (WireKind::Request(ids) | WireKind::Subscription(ids)) = &entry.kind;
		(ids.trait_id, ids.method_id) == (payload.trait_id, payload.method_id)
	})
}

/// The leg of `method` that `payload` carries, with the outcome when the leg has one.
fn leg(method: &WireEntry, payload: &Payload) -> Leg {
	let outcome = || Outcome::read(&payload.value);
	match (&method.kind, payload.message_type) {
		(WireKind::Request(_), MESSAGE_TYPE_REQUEST) => Leg::Plain("request"),
		(WireKind::Request(_), MESSAGE_TYPE_RESPONSE) => Leg::Ended("response", outcome()),
		(WireKind::Request(_), MESSAGE_TYPE_CANCEL) => Leg::Plain("cancel"),
		(WireKind::Subscription(_), MESSAGE_TYPE_START) => Leg::Plain("start"),
		(WireKind::Subscription(_), MESSAGE_TYPE_RECEIVE) => Leg::Plain("item"),
		(WireKind::Subscription(_), MESSAGE_TYPE_INTERRUPT) => Leg::Ended("interrupt", outcome()),
		(WireKind::Subscription(_), MESSAGE_TYPE_STOP) => Leg::Plain("stop"),
		(_, other) => Leg::Unknown(other),
	}
}

#[derive(derive_more::Display)]
enum Leg {
	Plain(&'static str),
	#[display("{_0} {_1}")]
	Ended(&'static str, Outcome),
	#[display("leg {_0}")]
	Unknown(u8),
}

/// How a response or an interrupt ended, read without the method's own types.
enum Outcome {
	Ok,
	Failed(CallError<()>),
	Unread,
}

impl Outcome {
	/// Every response and interrupt starts as a `Result` whose error is a [`CallError`].
	/// Its domain error is the method's own type, which stays unread.
	fn read(mut value: &[u8]) -> Self {
		match Result::<(), CallError<()>>::decode(&mut value) {
			Ok(Ok(())) => Self::Ok,
			Ok(Err(error)) => Self::Failed(error),
			Err(_) => Self::Unread,
		}
	}
}

impl fmt::Display for Outcome {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Ok => f.write_str("ok"),
			Self::Unread => f.write_str("with an outcome that does not decode"),
			Self::Failed(CallError::Domain(())) => f.write_str("failed with the method's own error"),
			Self::Failed(CallError::Denied) => f.write_str("denied"),
			Self::Failed(CallError::Unsupported) => f.write_str("unsupported"),
			Self::Failed(CallError::Cancelled) => f.write_str("cancelled"),
			Self::Failed(CallError::MalformedFrame { reason }) => {
				write!(f, "refused as malformed: {}", HostText::new(reason))
			},
			Self::Failed(CallError::HostFailure { reason }) => {
				write!(f, "failed in the host: {}", HostText::new(reason))
			},
		}
	}
}

#[cfg(test)]
mod tests;
