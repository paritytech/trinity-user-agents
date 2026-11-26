//! The host's WebRTC dialer, a JS object, as a [`WebRtcDialer`].

use smoldot_light::platform::SubstreamDirection;
use wasm_bindgen::prelude::*;

use crate::{WebRtcConnectionEvents, WebRtcDialer, WebRtcDialerError, WebRtcTarget};

#[wasm_bindgen(typescript_custom_section)]
const WEB_RTC_DIALER_TS: &str = r#"
/**
 * Opens WebRTC connections for the light client. Every method returns at once and reports back
 * through the connection's `WebRtcConnectionEvents`. Connection ids come from the light client,
 * substream ids from the dialer, unique within their connection.
 */
export interface WebRtcDialer {
  /** SHA-256 of the certificate every connection uses, or `null` while the dialer cannot dial. */
  localCertificateSha256(): Uint8Array | null;
  /**
   * Starts a connection to `ip` and UDP `port` that expects the peer's certificate to hash to
   * `remoteCertificateSha256`, using the certificate `localCertificateSha256` just returned. A
   * failure is reported with `events.connectionReset()`. Throwing ends the connection, and the
   * light client then calls `close`.
   */
  dial(
    connectionId: number,
    ip: string,
    port: number,
    remoteCertificateSha256: Uint8Array,
    events: WebRtcConnectionEvents,
  ): void;
  /**
   * Opens one outbound data channel, the negotiated channel 0 first, and reports it opened.
   * Throwing ends the connection.
   */
  openOutSubstream(connectionId: number): void;
  /**
   * Sends `data` as one data channel message. `data` is a view into the provider's memory that is
   * valid only during the call, so copy it to keep it. Throwing ends the connection.
   */
  send(connectionId: number, substreamId: number, data: Uint8Array): void;
  /** Closes a data channel the light client no longer uses. */
  closeSubstream(connectionId: number, substreamId: number): void;
  /** Closes a connection the light client no longer uses. */
  close(connectionId: number): void;
}
"#;

#[wasm_bindgen]
extern "C" {
	/// The JS object [`WEB_RTC_DIALER_TS`] declares.
	#[wasm_bindgen(typescript_type = "WebRtcDialer")]
	pub type JsWebRtcDialer;

	#[wasm_bindgen(method, catch, js_name = localCertificateSha256)]
	fn local_certificate_sha256(this: &JsWebRtcDialer) -> Result<Option<Vec<u8>>, JsValue>;

	#[wasm_bindgen(method, catch)]
	fn dial(
		this: &JsWebRtcDialer,
		connection_id: u32,
		ip: String,
		port: u16,
		remote_certificate_sha256: &[u8],
		events: ConnectionEvents,
	) -> Result<(), JsValue>;

	#[wasm_bindgen(method, catch, js_name = openOutSubstream)]
	fn open_out_substream(this: &JsWebRtcDialer, connection_id: u32) -> Result<(), JsValue>;

	#[wasm_bindgen(method, catch)]
	fn send(
		this: &JsWebRtcDialer,
		connection_id: u32,
		substream_id: u32,
		data: &[u8],
	) -> Result<(), JsValue>;

	#[wasm_bindgen(method, catch, js_name = closeSubstream)]
	fn close_substream(
		this: &JsWebRtcDialer,
		connection_id: u32,
		substream_id: u32,
	) -> Result<(), JsValue>;

	#[wasm_bindgen(method, catch)]
	fn close(this: &JsWebRtcDialer, connection_id: u32) -> Result<(), JsValue>;
}

/// The methods every dialer must have, checked when it is set.
const DIALER_METHODS: [&str; 6] =
	["localCertificateSha256", "dial", "openOutSubstream", "send", "closeSubstream", "close"];

/// A JS dialer the light client calls through [`WebRtcDialer`].
///
/// The JS value sits in a `SendWrapper` because the trait is `Send`, and wasm runs on one thread.
pub struct HostWebRtcDialer {
	dialer: send_wrapper::SendWrapper<JsWebRtcDialer>,
}

impl HostWebRtcDialer {
	/// Wrap `dialer`, failing when one of the [`WEB_RTC_DIALER_TS`] methods is missing.
	pub fn new(dialer: JsValue) -> Result<Self, JsError> {
		for name in DIALER_METHODS {
			let method = js_sys::Reflect::get(&dialer, &JsValue::from_str(name))
				.map_err(|_| JsError::new(&format!("the WebRTC dialer has no `{name}`")))?;
			if !method.is_function() {
				return Err(JsError::new(&format!("the WebRTC dialer `{name}` is not a function")));
			}
		}
		Ok(HostWebRtcDialer { dialer: send_wrapper::SendWrapper::new(dialer.unchecked_into()) })
	}

	fn report(call: &str, result: Result<(), JsValue>) {
		if let Err(error) = result {
			tracing::warn!("WebRTC dialer `{call}` threw: {}", super::describe_js(&error));
		}
	}
}

impl WebRtcDialer for HostWebRtcDialer {
	fn local_certificate_sha256(&self) -> Option<[u8; 32]> {
		match self.dialer.local_certificate_sha256() {
			Ok(certificate) => certificate?.try_into().ok(),
			Err(error) => {
				Self::report("localCertificateSha256", Err(error));
				None
			},
		}
	}

	fn dial(
		&self,
		connection_id: u32,
		target: WebRtcTarget,
		events: WebRtcConnectionEvents,
	) -> Result<(), WebRtcDialerError> {
		self.dialer
			.dial(
				connection_id,
				target.ip.to_string(),
				target.port,
				&target.remote_certificate_sha256,
				ConnectionEvents { events },
			)
			.map_err(thrown)
	}

	fn open_out_substream(&self, connection_id: u32) -> Result<(), WebRtcDialerError> {
		self.dialer.open_out_substream(connection_id).map_err(thrown)
	}

	fn send(
		&self,
		connection_id: u32,
		substream_id: u32,
		data: Vec<u8>,
	) -> Result<(), WebRtcDialerError> {
		self.dialer.send(connection_id, substream_id, &data).map_err(thrown)
	}

	fn close_substream(&self, connection_id: u32, substream_id: u32) {
		Self::report("closeSubstream", self.dialer.close_substream(connection_id, substream_id));
	}

	fn close(&self, connection_id: u32) {
		Self::report("close", self.dialer.close(connection_id));
	}
}

/// What a dialer method threw, as a [`WebRtcDialerError`].
fn thrown(error: JsValue) -> WebRtcDialerError {
	WebRtcDialerError::new(format!("the WebRTC dialer threw: {}", super::describe_js(&error)))
}

/// What the dialer reports about one connection. Calls after the light client let go of the
/// connection are ignored.
#[wasm_bindgen(js_name = WebRtcConnectionEvents)]
pub struct ConnectionEvents {
	events: WebRtcConnectionEvents,
}

#[wasm_bindgen(js_class = WebRtcConnectionEvents)]
impl ConnectionEvents {
	/// A data channel opened, `"outbound"` in answer to `openOutSubstream` or `"inbound"`. The
	/// substream is not written until `writable` gives it room.
	///
	/// Throws on any other direction.
	#[wasm_bindgen(js_name = substreamOpened)]
	pub fn substream_opened(
		&self,
		substream_id: u32,
		#[wasm_bindgen(unchecked_param_type = "\"inbound\" | \"outbound\"")] direction: &str,
	) -> Result<(), JsError> {
		let direction = match direction {
			"inbound" => SubstreamDirection::Inbound,
			"outbound" => SubstreamDirection::Outbound,
			_ => return Err(JsError::new(&format!("unknown substream direction `{direction}`"))),
		};
		self.events.substream_opened(substream_id, direction);
		Ok(())
	}

	/// The data channel received `data`.
	pub fn data(&self, substream_id: u32, data: &[u8]) {
		self.events.data(substream_id, data);
	}

	/// The data channel can take `bytes` more bytes.
	pub fn writable(&self, substream_id: u32, bytes: u32) {
		self.events.writable(substream_id, bytes);
	}

	/// The data channel closed or failed.
	#[wasm_bindgen(js_name = substreamReset)]
	pub fn substream_reset(&self, substream_id: u32) {
		self.events.substream_reset(substream_id);
	}

	/// The connection failed to open or closed.
	#[wasm_bindgen(js_name = connectionReset)]
	pub fn connection_reset(&self) {
		self.events.connection_reset();
	}
}
