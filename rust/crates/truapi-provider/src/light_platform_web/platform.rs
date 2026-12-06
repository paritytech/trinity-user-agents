// Copyright 2019-2026 Parity Technologies (UK) Ltd.
// This file is dual-licensed as Apache-2.0 or GPL-3.0; see LICENSE-APACHE.
// Vendored from subxt-lightclient 0.50.1 (src/platform/wasm_platform.rs), used under Apache-2.0.

use super::{helpers::Socket, socket::WasmSocket};
use crate::webrtc::{WebRtcConnection, WebRtcDialer, WebRtcDialing, WebRtcTarget};

use core::{
	fmt::{self, Write as _},
	net::IpAddr,
	time::Duration,
};
use futures::prelude::*;
use smoldot::libp2p::with_buffers;
use smoldot_light::platform::{
	Address, ConnectionType, LogLevel, MultiStreamAddress, MultiStreamWebRtcConnection,
	PlatformRef, SubstreamDirection,
};

use std::{io, net::SocketAddr, pin::Pin, sync::Arc};

const LOG_TARGET: &str = "subxt-platform-wasm";

/// Browser [`PlatformRef`] backing the embedded light client: tasks run on the
/// JS event loop, peers are dialed over the browser `WebSocket`, and over
/// WebRTC through the host's dialer when it gave one.
#[derive(Clone)]
pub struct SubxtPlatform {
	/// The WebSocket connections it opens.
	connection_types: crate::ConnectionTypes,
	/// Opens WebRTC connections. Without it no WebRTC peer is dialed.
	webrtc: Option<Arc<WebRtcDialing>>,
}

impl SubxtPlatform {
	/// Create a browser platform that opens `connection_types`, and WebRTC
	/// connections through `webrtc_dialer`. All per-connection state lives in
	/// the connections it opens.
	pub fn new(
		connection_types: crate::ConnectionTypes,
		webrtc_dialer: Option<Arc<dyn WebRtcDialer>>,
	) -> Self {
		SubxtPlatform {
			connection_types,
			webrtc: webrtc_dialer.map(|dialer| Arc::new(WebRtcDialing::new(dialer))),
		}
	}
}

impl PlatformRef for SubxtPlatform {
	type Delay = super::helpers::Delay;
	type Instant = super::helpers::Instant;
	type MultiStream = WebRtcConnection;
	type Stream = super::helpers::Stream;
	type StreamConnectFuture = future::Ready<Self::Stream>;
	type MultiStreamConnectFuture = future::Ready<MultiStreamWebRtcConnection<Self::MultiStream>>;
	type ReadWriteAccess<'a> = with_buffers::ReadWriteAccess<'a, Self::Instant>;
	type StreamUpdateFuture<'a> = future::BoxFuture<'a, ()>;
	type StreamErrorRef<'a> = &'a std::io::Error;
	type NextSubstreamFuture<'a> =
		future::BoxFuture<'a, Option<(Self::Stream, SubstreamDirection)>>;

	fn now_from_unix_epoch(&self) -> Duration {
		super::helpers::now_from_unix_epoch()
	}

	fn now(&self) -> Self::Instant {
		super::helpers::now()
	}

	fn fill_random_bytes(&self, buffer: &mut [u8]) {
		// This could fail if the system does not have access to a good source of entropy.
		// Note: `rand::RngCore::fill_bytes` also panics on errors and `rand::OsCore` calls
		// identically into `getrandom::getrandom`.
		getrandom::getrandom(buffer).expect("Cannot fill random bytes");
	}

	fn sleep(&self, duration: Duration) -> Self::Delay {
		super::helpers::sleep(duration)
	}

	fn sleep_until(&self, when: Self::Instant) -> Self::Delay {
		self.sleep(when.saturating_duration_since(self.now()))
	}

	fn spawn_task(
		&self,
		_task_name: std::borrow::Cow<'_, str>,
		task: impl future::Future<Output = ()> + Send + 'static,
	) {
		wasm_bindgen_futures::spawn_local(task);
	}

	fn client_name(&self) -> std::borrow::Cow<'_, str> {
		// Report this crate so peer/telemetry attribution names the client
		// that is actually connecting, consistent with the native
		// `DefaultPlatform` identity.
		env!("CARGO_PKG_NAME").into()
	}

	fn client_version(&self) -> std::borrow::Cow<'_, str> {
		env!("CARGO_PKG_VERSION").into()
	}

	fn supports_connection_type(&self, connection_type: ConnectionType) -> bool {
		let result = match connection_type {
			// The browser cannot resolve a name for WebRTC, so only an IP is dialed.
			ConnectionType::WebRtcIpv4 | ConnectionType::WebRtcIpv6 => self.webrtc.is_some(),
			_ => self.connection_types.allows(connection_type),
		};

		tracing::trace!(
			target: LOG_TARGET,
			"Supports connection type={:?} result={}",
			connection_type, result
		);

		result
	}

	fn can_connect_now(&self, connection_type: ConnectionType) -> bool {
		match connection_type {
			ConnectionType::WebRtcIpv4 | ConnectionType::WebRtcIpv6 => {
				self.webrtc.as_ref().is_some_and(|webrtc| webrtc.can_dial())
			},
			_ => true,
		}
	}

	fn connect_stream(&self, multiaddr: Address) -> Self::StreamConnectFuture {
		tracing::trace!(target: LOG_TARGET, "Connect stream to multiaddr={:?}", multiaddr);

		// `PlatformRef` trait guarantees that `connect_stream` is only called with addresses
		// stated in `supports_connection_type`.
		let addr = match multiaddr {
			Address::WebSocketDns { hostname, port, secure: true } => {
				format!("wss://{hostname}:{port}")
			},
			Address::WebSocketDns { hostname, port, secure: false } => {
				format!("ws://{hostname}:{port}")
			},
			Address::WebSocketIp { ip: IpAddr::V4(ip), port } => {
				let addr = SocketAddr::from((ip, port));
				format!("ws://{addr}")
			},
			Address::WebSocketIp { ip: IpAddr::V6(ip), port } => {
				let addr = SocketAddr::from((ip, port));
				format!("ws://{addr}")
			},

			// The API user of the `PlatformRef` trait is never supposed to open connections of
			// a type that isn't supported.
			_ => {
				unreachable!(
					"Connecting to an address not supported. This code path indicates a bug in smoldot. Please raise an issue at https://github.com/smol-dot/smoldot/issues"
				)
			},
		};

		let socket_future = async move {
			tracing::debug!(target: LOG_TARGET, "Connecting to addr={addr}");
			WasmSocket::new(addr.as_str())
				.map(Socket::WebSocket)
				.map_err(|err| std::io::Error::other(err.to_string()))
		};

		future::ready(super::helpers::Stream(with_buffers::WithBuffers::new(Box::pin(
			socket_future,
		))))
	}

	fn connect_multistream(&self, address: MultiStreamAddress) -> Self::MultiStreamConnectFuture {
		// `PlatformRef` only hands over addresses `supports_connection_type` accepted, which
		// needs a dialer and an IP.
		let (Some(webrtc), MultiStreamAddress::WebRtc { ip, port, remote_certificate_sha256 }) =
			(&self.webrtc, address)
		else {
			unreachable!("smoldot dialed a WebRTC address the platform refused")
		};
		tracing::trace!(target: LOG_TARGET, "Connect WebRTC to ip={ip} port={port}");
		let target =
			WebRtcTarget { ip, port, remote_certificate_sha256: *remote_certificate_sha256 };
		let (connection, local_tls_certificate_sha256) = webrtc.connect(target);
		future::ready(MultiStreamWebRtcConnection { connection, local_tls_certificate_sha256 })
	}

	fn open_out_substream(&self, connection: &mut Self::MultiStream) {
		connection.open_out_substream();
	}

	fn next_substream<'a>(
		&self,
		connection: &'a mut Self::MultiStream,
	) -> Self::NextSubstreamFuture<'a> {
		Box::pin(future::poll_fn(move |cx| {
			connection.poll_next_substream(cx).map(|next| {
				next.map(|(substream, direction)| {
					let socket = future::ready(Ok(Socket::WebRtc(substream))).boxed();
					(super::helpers::Stream(with_buffers::WithBuffers::new(socket)), direction)
				})
			})
		}))
	}

	fn read_write_access<'a>(
		&self,
		stream: Pin<&'a mut Self::Stream>,
	) -> Result<Self::ReadWriteAccess<'a>, &'a io::Error> {
		let stream = stream.project();
		stream.0.read_write_access(Self::Instant::now())
	}

	fn wait_read_write_again<'a>(
		&self,
		stream: Pin<&'a mut Self::Stream>,
	) -> Self::StreamUpdateFuture<'a> {
		let stream = stream.project();
		Box::pin(stream.0.wait_read_write_again(|when| async move {
			let now = super::helpers::now();
			let duration = when.saturating_duration_since(now);
			super::helpers::sleep(duration).await;
		}))
	}

	fn log<'a>(
		&self,
		log_level: LogLevel,
		log_target: &'a str,
		message: &'a str,
		key_values: impl Iterator<Item = (&'a str, &'a dyn fmt::Display)>,
	) {
		// Gate smoldot's lines on the same tracing level as the provider's own
		// logs — the identical check tracing's macros make — so a level set via
		// `setLogLevel` suppresses smoldot output at the source (before
		// formatting), not merely at the subscriber.
		let level = match log_level {
			LogLevel::Error => tracing::Level::ERROR,
			LogLevel::Warn => tracing::Level::WARN,
			LogLevel::Info => tracing::Level::INFO,
			LogLevel::Debug => tracing::Level::DEBUG,
			LogLevel::Trace => tracing::Level::TRACE,
		};
		if level > tracing::level_filters::LevelFilter::current() {
			return;
		}

		let mut message_build = String::with_capacity(128);
		message_build.push_str(message);
		let mut first = true;
		for (key, value) in key_values {
			if first {
				let _ = write!(message_build, "; ");
				first = false;
			} else {
				let _ = write!(message_build, ", ");
			}
			let _ = write!(message_build, "{key}={value}");
		}

		match log_level {
			LogLevel::Error => tracing::error!("target={log_target} {message_build}"),
			LogLevel::Warn => tracing::warn!("target={log_target} {message_build}"),
			LogLevel::Info => tracing::info!("target={log_target} {message_build}"),
			LogLevel::Debug => tracing::debug!("target={log_target} {message_build}"),
			LogLevel::Trace => tracing::trace!("target={log_target} {message_build}"),
		};
	}
}
