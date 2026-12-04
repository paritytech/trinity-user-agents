// Copyright 2019-2026 Parity Technologies (UK) Ltd.
// This file is dual-licensed as Apache-2.0 or GPL-3.0; see LICENSE-APACHE.
// Vendored from subxt-lightclient 0.50.1 (src/platform/wasm_helpers.rs), used under Apache-2.0.

//! Wasm implementation for the light client's platform using
//! custom websockets.

use super::socket::WasmSocket;
use crate::webrtc::WebRtcSubstream;

use core::{
	pin::Pin,
	task::{Context, Poll},
	time::Duration,
};
use futures::{
	FutureExt, future,
	io::{AsyncRead, AsyncWrite},
};
use std::io;

pub fn now_from_unix_epoch() -> Duration {
	web_time::SystemTime::now()
		.duration_since(web_time::SystemTime::UNIX_EPOCH)
		.unwrap_or_else(|_| {
			panic!("Invalid systime cannot be configured earlier than `UNIX_EPOCH`")
		})
}

pub type Instant = web_time::Instant;

pub fn now() -> Instant {
	web_time::Instant::now()
}

pub type Delay = future::BoxFuture<'static, ()>;

pub fn sleep(duration: Duration) -> Delay {
	futures_timer::Delay::new(duration).boxed()
}

/// Implementation detail of a stream from the `SubxtPlatform`.
#[pin_project::pin_project]
pub struct Stream(
	#[pin]
	pub  smoldot::libp2p::with_buffers::WithBuffers<
		future::BoxFuture<'static, Result<Socket, std::io::Error>>,
		Socket,
		Instant,
	>,
);

/// What a [`Stream`] reads from and writes to: a whole WebSocket connection, or one data channel
/// of a WebRTC connection.
pub enum Socket {
	/// A WebSocket connection.
	WebSocket(WasmSocket),
	/// A data channel of a WebRTC connection.
	WebRtc(WebRtcSubstream),
}

impl AsyncRead for Socket {
	fn poll_read(
		self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffer: &mut [u8],
	) -> Poll<io::Result<usize>> {
		match self.get_mut() {
			Socket::WebSocket(socket) => Pin::new(socket).poll_read(cx, buffer),
			Socket::WebRtc(substream) => Pin::new(substream).poll_read(cx, buffer),
		}
	}
}

impl AsyncWrite for Socket {
	fn poll_write(
		self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffer: &[u8],
	) -> Poll<io::Result<usize>> {
		match self.get_mut() {
			Socket::WebSocket(socket) => Pin::new(socket).poll_write(cx, buffer),
			Socket::WebRtc(substream) => Pin::new(substream).poll_write(cx, buffer),
		}
	}

	fn poll_write_vectored(
		self: Pin<&mut Self>,
		cx: &mut Context<'_>,
		buffers: &[io::IoSlice<'_>],
	) -> Poll<io::Result<usize>> {
		match self.get_mut() {
			Socket::WebSocket(socket) => Pin::new(socket).poll_write_vectored(cx, buffers),
			Socket::WebRtc(substream) => Pin::new(substream).poll_write_vectored(cx, buffers),
		}
	}

	fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
		match self.get_mut() {
			Socket::WebSocket(socket) => Pin::new(socket).poll_flush(cx),
			Socket::WebRtc(substream) => Pin::new(substream).poll_flush(cx),
		}
	}

	fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
		match self.get_mut() {
			Socket::WebSocket(socket) => Pin::new(socket).poll_close(cx),
			Socket::WebRtc(substream) => Pin::new(substream).poll_close(cx),
		}
	}
}
