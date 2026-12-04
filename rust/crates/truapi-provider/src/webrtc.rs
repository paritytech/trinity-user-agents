//! WebRTC connections the host opens for the light client.
//!
//! The light client never touches a WebRTC API. It asks a host-supplied [`WebRtcDialer`] to dial
//! a peer and to open, write and close data channels, and the host reports back through the
//! connection's [`WebRtcConnectionEvents`]. Where the data channels live, in the same page or in
//! another context the host relays to, is the host's choice. smoldot runs the libp2p framing and
//! the Noise handshake on top of the raw data channel bytes.

use core::{
	net::IpAddr,
	pin::Pin,
	sync::atomic::{AtomicU32, Ordering},
	task::{Context, Poll, Waker},
};
use std::{
	collections::{HashMap, VecDeque},
	io,
	sync::{Arc, Mutex, Weak},
};

use futures::io::{AsyncRead, AsyncWrite};
use smoldot_light::platform::SubstreamDirection;

/// Opens and drives WebRTC connections on behalf of the light client.
///
/// Every method returns at once. Results come back through the [`WebRtcConnectionEvents`] handed
/// to [`dial`](Self::dial). Connection and substream ids are the light client's and the host's
/// respectively, and are unique for the life of the dialer and of the connection.
///
/// smoldot asks its platform to be unwind safe, hence the bound.
pub trait WebRtcDialer: Send + Sync + core::panic::RefUnwindSafe {
	/// SHA-256 of the certificate every connection uses at the DTLS layer, or `None` while the
	/// host cannot dial. The same certificate serves every connection until this changes.
	fn local_certificate_sha256(&self) -> Option<[u8; 32]>;

	/// Start a connection to `target` under `connection_id`, reporting through `events`.
	///
	/// The connection must use the certificate [`local_certificate_sha256`] returned just before
	/// this call. A connection that cannot be opened is reported with
	/// [`WebRtcConnectionEvents::connection_reset`].
	///
	/// Fails when the dial cannot even start. The light client then ends the connection and
	/// calls [`close`](Self::close).
	///
	/// [`local_certificate_sha256`]: Self::local_certificate_sha256
	fn dial(
		&self,
		connection_id: u32,
		target: WebRtcTarget,
		events: WebRtcConnectionEvents,
	) -> Result<(), WebRtcDialerError>;

	/// Open one outbound data channel. Its opening is reported with
	/// [`WebRtcConnectionEvents::substream_opened`]. The first one on a connection is the
	/// negotiated channel with id 0 that the libp2p handshake runs on.
	///
	/// Fails when the data channel cannot be opened. The light client then ends the connection
	/// and calls [`close`](Self::close).
	fn open_out_substream(&self, connection_id: u32) -> Result<(), WebRtcDialerError>;

	/// Send `data` as one data channel message.
	///
	/// Fails when the message cannot be sent. The light client then ends the connection and
	/// calls [`close`](Self::close).
	fn send(
		&self,
		connection_id: u32,
		substream_id: u32,
		data: Vec<u8>,
	) -> Result<(), WebRtcDialerError>;

	/// Close a data channel the light client no longer uses.
	fn close_substream(&self, connection_id: u32, substream_id: u32);

	/// Close a connection the light client no longer uses, with all its data channels.
	fn close(&self, connection_id: u32);
}

/// A [`WebRtcDialer`] call failed, such as the host's WebRTC API throwing.
#[derive(Debug, derive_more::Display, derive_more::Error)]
#[display("{reason}")]
pub struct WebRtcDialerError {
	reason: String,
}

impl WebRtcDialerError {
	/// A failure described by `reason`.
	pub fn new(reason: impl Into<String>) -> Self {
		WebRtcDialerError { reason: reason.into() }
	}
}

/// A peer to dial over WebRTC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebRtcTarget {
	/// The peer's IP address.
	pub ip: IpAddr,
	/// The peer's UDP port.
	pub port: u16,
	/// SHA-256 of the certificate the peer presents at the DTLS layer.
	pub remote_certificate_sha256: [u8; 32],
}

/// What the host reports about one connection it dialed.
///
/// Calls after the light client dropped the connection, or after
/// [`connection_reset`](Self::connection_reset), are ignored.
#[derive(Clone)]
pub struct WebRtcConnectionEvents {
	shared: Weak<Mutex<ConnectionState>>,
}

impl WebRtcConnectionEvents {
	/// A data channel opened, inbound or in answer to
	/// [`WebRtcDialer::open_out_substream`]. `substream_id` must not be in use on the connection.
	/// The substream may not be written until [`writable`](Self::writable) gives it room.
	pub fn substream_opened(&self, substream_id: u32, direction: SubstreamDirection) {
		self.with_state(|state| {
			// A repeated id would take over the live substream's bytes and writable bytes.
			if state.substreams.contains_key(&substream_id) {
				tracing::warn!("WebRTC dialer reported substream {substream_id} opened twice");
				return;
			}
			state.substreams.insert(substream_id, SubstreamState::default());
			state.opened.push_back((substream_id, direction));
			wake(&mut state.next_substream_waker);
		});
	}

	/// The data channel received `data`.
	pub fn data(&self, substream_id: u32, data: &[u8]) {
		self.with_substream(substream_id, |substream| {
			substream.incoming.extend(data);
			wake(&mut substream.waker);
		});
	}

	/// The data channel can take `bytes` more bytes, such as once bytes it buffered went out.
	pub fn writable(&self, substream_id: u32, bytes: u32) {
		self.with_substream(substream_id, |substream| {
			substream.writable_bytes = substream.writable_bytes.saturating_add(i64::from(bytes));
			wake(&mut substream.waker);
		});
	}

	/// The data channel closed or failed.
	pub fn substream_reset(&self, substream_id: u32) {
		self.with_substream(substream_id, |substream| {
			substream.reset = true;
			wake(&mut substream.waker);
		});
	}

	/// The connection failed to open or closed, with all its data channels.
	pub fn connection_reset(&self) {
		self.with_state(ConnectionState::reset);
	}

	fn with_state(&self, update: impl FnOnce(&mut ConnectionState)) {
		let Some(shared) = self.shared.upgrade() else { return };
		let mut state = shared.lock().expect("WebRTC connection mutex poisoned");
		if !state.reset {
			update(&mut state);
		}
	}

	fn with_substream(&self, substream_id: u32, update: impl FnOnce(&mut SubstreamState)) {
		self.with_state(|state| {
			if let Some(substream) = state.substreams.get_mut(&substream_id) {
				update(substream);
			}
		});
	}
}

/// Dials WebRTC connections through one [`WebRtcDialer`].
pub struct WebRtcDialing {
	dialer: Arc<dyn WebRtcDialer>,
	next_connection_id: AtomicU32,
}

impl WebRtcDialing {
	/// Dial through `dialer`.
	pub fn new(dialer: Arc<dyn WebRtcDialer>) -> Self {
		WebRtcDialing { dialer, next_connection_id: AtomicU32::new(0) }
	}

	/// Whether the dialer can dial now, that is whether it has a certificate.
	pub fn can_dial(&self) -> bool {
		self.dialer.local_certificate_sha256().is_some()
	}

	/// Start a connection to `target`, and return it with the SHA-256 of the local certificate.
	///
	/// When the dialer cannot dial, the connection is returned already reset, so the light
	/// client drops it as it would a failed dial.
	pub fn connect(&self, target: WebRtcTarget) -> (WebRtcConnection, [u8; 32]) {
		let id = self.next_connection_id.fetch_add(1, Ordering::Relaxed);
		let shared = Arc::new(Mutex::new(ConnectionState::default()));
		let connection =
			WebRtcConnection { id, shared: Arc::clone(&shared), dialer: Arc::clone(&self.dialer) };
		let Some(certificate) = self.dialer.local_certificate_sha256() else {
			shared.lock().expect("WebRTC connection mutex poisoned").reset();
			return (connection, [0; 32]);
		};
		let events = WebRtcConnectionEvents { shared: Arc::downgrade(&shared) };
		if let Err(error) = self.dialer.dial(id, target, events) {
			end_failed_connection(&shared, &*self.dialer, id, "dial", &error);
		}
		(connection, certificate)
	}
}

/// One WebRTC connection the light client holds. Dropping it closes the connection.
pub struct WebRtcConnection {
	id: u32,
	shared: Arc<Mutex<ConnectionState>>,
	dialer: Arc<dyn WebRtcDialer>,
}

impl WebRtcConnection {
	/// Ask for one more outbound substream, which [`poll_next_substream`] yields once open.
	///
	/// [`poll_next_substream`]: Self::poll_next_substream
	pub fn open_out_substream(&self) {
		if self.shared.lock().expect("WebRTC connection mutex poisoned").reset {
			return;
		}
		if let Err(error) = self.dialer.open_out_substream(self.id) {
			end_failed_connection(&self.shared, &*self.dialer, self.id, "openOutSubstream", &error);
		}
	}

	/// The next substream that opened, or `None` once the connection is reset.
	pub fn poll_next_substream(
		&self,
		cx: &mut Context<'_>,
	) -> Poll<Option<(WebRtcSubstream, SubstreamDirection)>> {
		let mut state = self.shared.lock().expect("WebRTC connection mutex poisoned");
		if state.reset {
			return Poll::Ready(None);
		}
		let Some((substream_id, direction)) = state.opened.pop_front() else {
			state.next_substream_waker = Some(cx.waker().clone());
			return Poll::Pending;
		};
		let substream = WebRtcSubstream {
			connection_id: self.id,
			substream_id,
			shared: Arc::clone(&self.shared),
			dialer: Arc::clone(&self.dialer),
			outgoing: Vec::new(),
		};
		Poll::Ready(Some((substream, direction)))
	}
}

impl Drop for WebRtcConnection {
	// Skips the close instead of panicking on a poisoned lock: a panic here while another panic
	// unwinds aborts the process.
	fn drop(&mut self) {
		let was_reset = {
			let Ok(mut state) = self.shared.lock() else { return };
			let was_reset = state.reset;
			state.reset();
			was_reset
		};
		if !was_reset {
			self.dialer.close(self.id);
		}
	}
}

/// One data channel of a [`WebRtcConnection`]. Dropping it closes the data channel.
///
/// Each write is sent as whole libp2p frames, one per data channel message, since a peer may
/// decode each message as exactly one frame.
pub struct WebRtcSubstream {
	connection_id: u32,
	substream_id: u32,
	shared: Arc<Mutex<ConnectionState>>,
	dialer: Arc<dyn WebRtcDialer>,
	/// Written bytes that do not yet make a whole frame.
	outgoing: Vec<u8>,
}

impl WebRtcSubstream {
	/// Runs `check` on this substream's state, or fails when the substream or its connection
	/// was reset.
	fn with_state<T>(
		&self,
		cx: &mut Context<'_>,
		check: impl FnOnce(&mut SubstreamState) -> Poll<T>,
	) -> Poll<io::Result<T>> {
		let mut state = self.shared.lock().expect("WebRTC connection mutex poisoned");
		let substream = match state.substreams.get_mut(&self.substream_id) {
			Some(substream) if !substream.reset => substream,
			_ => return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
		};
		match check(substream) {
			Poll::Ready(value) => Poll::Ready(Ok(value)),
			Poll::Pending => {
				substream.waker = Some(cx.waker().clone());
				Poll::Pending
			},
		}
	}
}

impl AsyncRead for WebRtcSubstream {
	/// Bytes that arrived before a reset are still read, and the reset is reported after them.
	fn poll_read(
		self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffer: &mut [u8],
	) -> Poll<io::Result<usize>> {
		let mut state = self.shared.lock().expect("WebRTC connection mutex poisoned");
		let Some(substream) = state.substreams.get_mut(&self.substream_id) else {
			return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
		};
		if !substream.incoming.is_empty() {
			let count = substream.incoming.len().min(buffer.len());
			for (slot, byte) in buffer.iter_mut().zip(substream.incoming.drain(..count)) {
				*slot = byte;
			}
			return Poll::Ready(Ok(count));
		}
		if substream.reset {
			return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
		}
		substream.waker = Some(cx.waker().clone());
		Poll::Pending
	}
}

impl AsyncWrite for WebRtcSubstream {
	fn poll_write(
		self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffer: &[u8],
	) -> Poll<io::Result<usize>> {
		self.poll_write_vectored(cx, &[io::IoSlice::new(buffer)])
	}

	fn poll_write_vectored(
		mut self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffers: &[io::IoSlice<'_>],
	) -> Poll<io::Result<usize>> {
		let written: usize = buffers.iter().map(|buffer| buffer.len()).sum();
		// A failed write makes the light client drop what it read in the same pass, so while a
		// reset substream still has unread bytes, writes are dropped and the reset waits for the
		// read to report it.
		if self
			.shared
			.lock()
			.expect("WebRTC connection mutex poisoned")
			.substreams
			.get(&self.substream_id)
			.is_some_and(|substream| substream.reset && !substream.incoming.is_empty())
		{
			return Poll::Ready(Ok(written));
		}
		let has_room = self.with_state(cx, |substream| {
			if substream.writable_bytes > 0 { Poll::Ready(()) } else { Poll::Pending }
		});
		match has_room {
			Poll::Ready(Ok(())) => {},
			Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
			Poll::Pending => return Poll::Pending,
		}

		for buffer in buffers {
			self.outgoing.extend_from_slice(buffer);
		}
		let frames = take_whole_frames(&mut self.outgoing);
		let sent: usize = frames.iter().map(Vec::len).sum();
		if let Some(substream) = self
			.shared
			.lock()
			.expect("WebRTC connection mutex poisoned")
			.substreams
			.get_mut(&self.substream_id)
		{
			substream.writable_bytes -= i64::try_from(sent).unwrap_or(i64::MAX);
		}
		// The dialer is called with no lock held, as a host may report events from inside it.
		for frame in frames {
			if let Err(error) = self.dialer.send(self.connection_id, self.substream_id, frame) {
				end_failed_connection(
					&self.shared,
					&*self.dialer,
					self.connection_id,
					"send",
					&error,
				);
				return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
			}
		}
		Poll::Ready(Ok(written))
	}

	fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
		Poll::Ready(Ok(()))
	}

	/// The libp2p framing closes the writing side with a flag of its own, so this does nothing.
	fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
		Poll::Ready(Ok(()))
	}
}

impl Drop for WebRtcSubstream {
	// Skips the close instead of panicking on a poisoned lock: a panic here while another panic
	// unwinds aborts the process.
	fn drop(&mut self) {
		let was_open = {
			let Ok(mut state) = self.shared.lock() else { return };
			let removed = state.substreams.remove(&self.substream_id);
			!state.reset && removed.is_some_and(|substream| !substream.reset)
		};
		if was_open {
			self.dialer.close_substream(self.connection_id, self.substream_id);
		}
	}
}

#[derive(Default)]
struct ConnectionState {
	reset: bool,
	/// Substreams that opened and that the light client has not taken yet.
	opened: VecDeque<(u32, SubstreamDirection)>,
	substreams: HashMap<u32, SubstreamState>,
	next_substream_waker: Option<Waker>,
}

impl ConnectionState {
	fn reset(&mut self) {
		self.reset = true;
		self.opened.clear();
		wake(&mut self.next_substream_waker);
		for substream in self.substreams.values_mut() {
			substream.reset = true;
			wake(&mut substream.waker);
		}
	}
}

#[derive(Default)]
struct SubstreamState {
	incoming: VecDeque<u8>,
	/// Bytes the data channel can still take. Goes below zero when a whole frame is larger than
	/// what was left, and the next write then waits for [`WebRtcConnectionEvents::writable`].
	writable_bytes: i64,
	reset: bool,
	waker: Option<Waker>,
}

/// Ends connection `connection_id` after the dialer failed `call`, and tells the dialer to close
/// whatever it opened for it. Called with no lock held.
fn end_failed_connection(
	shared: &Mutex<ConnectionState>,
	dialer: &dyn WebRtcDialer,
	connection_id: u32,
	call: &str,
	error: &WebRtcDialerError,
) {
	tracing::warn!("WebRTC dialer `{call}` failed, ending the connection: {error}");
	shared.lock().expect("WebRTC connection mutex poisoned").reset();
	dialer.close(connection_id);
}

fn wake(waker: &mut Option<Waker>) {
	if let Some(waker) = waker.take() {
		waker.wake();
	}
}

/// Removes every whole libp2p WebRTC frame from the front of `bytes`, each a LEB128 length
/// followed by that many bytes, and leaves a trailing partial frame in place.
fn take_whole_frames(bytes: &mut Vec<u8>) -> Vec<Vec<u8>> {
	let mut frames = Vec::new();
	let mut start = 0;
	while let Some((length, prefix)) = read_leb128(&bytes[start..]) {
		let end = start + prefix + length;
		if end > bytes.len() {
			break;
		}
		frames.push(bytes[start..end].to_vec());
		start = end;
	}
	bytes.drain(..start);
	frames
}

/// The LEB128 value at the front of `bytes` and the bytes it takes, or `None` when incomplete.
fn read_leb128(bytes: &[u8]) -> Option<(usize, usize)> {
	let mut value = 0u64;
	for (index, byte) in bytes.iter().enumerate().take(LEB128_U64_MAX_LEN) {
		value |= u64::from(byte & 0x7f) << (7 * index);
		if byte & 0x80 == 0 {
			return Some((usize::try_from(value).ok()?, index + 1));
		}
	}
	None
}

/// Bytes a LEB128-encoded `u64` takes at most.
const LEB128_U64_MAX_LEN: usize = 10;

#[cfg(test)]
mod tests;
