//! wasm-bindgen surface. Exposes [`WasmProductRuntime`] to JavaScript hosts so
//! they can wire the TrUAPI core into a browser or worker shell.
//!
//! The browser side hands a `callbacks` object (a `JsBridge`) to the
//! constructor. The bridge implements every host-side capability the
//! [`crate::platform::Platform`] trait set requires. Internally the bridge
//! is wrapped in a [`SendWrapper`] so it satisfies the `Send` bound the
//! platform trait set imposes; sound on wasm32 because the runtime is
//! single-threaded.

use core::{
	cell::Cell,
	future::Future,
	pin::Pin,
	task::{Context, Poll},
};
use std::{
	rc::Rc,
	sync::{
		Arc,
		atomic::{AtomicBool, Ordering},
	},
};

use crate::platform::{
<<<<<<< ours
	ChainProvider, ChatPlatform, ContactsPlatform, ExecutableKind, HostInfo, JsonRpcConnection,
	PairingHostConfig, PlatformInfo, ProductContext, ProductId, ProductIdError, ProviderError,
	RuntimeConfigValidationError, Stack, StackRefresh,
||||||| base
	ChainProvider, ChatPlatform, ContactsPlatform, ExecutableKind, GamePlatform, HostInfo,
	JsonRpcConnection, PairingHostConfig, PermissionStatusHost, PlatformInfo, PocketPlatform,
	ProductContext, ProductId, ProductIdError, ProviderError, RuntimeConfigValidationError,
	ScannerPlatform,
=======
	ChainProvider, ChatPlatform, ContactsPlatform, ExecutableKind, GamePlatform, HopProvider,
	HostInfo, JsonRpcConnection, PairingHostConfig, PermissionStatusHost, PlatformInfo,
	PocketPlatform, ProductContext, ProductId, ProductIdError, ProfilePlatform, ProviderError,
	RuntimeConfigValidationError, ScannerPlatform,
>>>>>>> theirs
};
#[cfg(feature = "wasm-signing-host")]
use crate::platform::{CoinageWalletHost, IdentityBackendHost, SigningHostConfig};
use futures::{
	channel::mpsc,
	future::{AbortHandle, Abortable},
	stream::{self, BoxStream, Stream, StreamExt},
};
use js_sys::{Array, Function, Reflect, Uint8Array};
use parity_scale_codec::{Decode, Encode};
use send_wrapper::SendWrapper;
use truapi::{
	latest::{GenericError, HostPlatform},
	v01,
};
use wasm_bindgen::{JsCast, prelude::*};

#[cfg(feature = "wasm-signing-host")]
use crate::SigningHost;
use crate::{
	ChannelId, DebugEvent, DebugSink, FrameSink, HostRuntime, PairingHost,
	PermissionAuthorizationRequest, PermissionAuthorizationStatus, ProductRuntime, Spawner,
	host_logic::{root_entropy::RootEntropy, worker::WorkerTransition},
	runtime::HostRole,
};

mod generated_bridge;
<<<<<<< ours
mod stack;
||||||| base
=======
mod receiving;

pub use receiving::WasmNotificationReceiver;
>>>>>>> theirs

use generated_bridge::JsBridge;
use stack::{stack_from_js, stack_status_to_js, start_refresh};

/// Per-core JS channel: outgoing frames and teardown for one product core.
struct CoreChannel {
	emit_frame: Function,
	dispose: Function,
}

impl CoreChannel {
	fn from_js(callbacks: &JsValue) -> Result<Self, JsValue> {
		Ok(Self {
			emit_frame: get_function(callbacks, "emitFrame")?,
			dispose: get_optional_function(callbacks, "dispose")?.unwrap_or_else(noop_function),
		})
	}
}

struct WasmFrameSink {
	emit_frame: SendWrapper<Function>,
}

impl FrameSink for WasmFrameSink {
	fn emit_frame(&self, frame: Vec<u8>) {
		let frame = Uint8Array::from(frame.as_slice());
		if let Err(err) = self.emit_frame.call1(&JsValue::NULL, &frame) {
			web_sys::console::error_1(&err);
		}
	}
}

/// This core's wire-contract fingerprint, for a host to stamp on each debug
/// envelope it forwards to the debugger.
///
/// The frames a web host taps are encoded by *this* core, so the identity the
/// debugger checks has to come from here. A host that stamped its JS client's
/// hash instead would attest to a table it did not encode with: `dist/wasm/web/`
/// is a hand-built, gitignored artifact, so a stale core paired with a fresh
/// client would pass the identity check while emitting frames from a different
/// contract - exactly the silent mis-decode the fingerprint exists to stop.
#[wasm_bindgen(js_name = wireSchemaHash)]
pub fn wire_schema_hash() -> String {
	crate::generated::wire_table::TRUAPI_WIRE_SCHEMA_HASH.to_string()
}

/// Streams tapped debug frames out to a JS `debugEmit(channelId, dir, frame)`
/// callback so the host worker can forward them to the debugger it dials.
/// Dev-only: installed only when the host provides the callback, and
/// fire-and-forget - a failing callback is logged, never propagated.
struct WasmDebugSink {
	emit: SendWrapper<Function>,
}

impl DebugSink for WasmDebugSink {
	fn emit(&self, event: DebugEvent) {
		let DebugEvent::Frame { channel_id, dir, bytes } = event;
		let frame = Uint8Array::from(bytes.as_slice());
		if let Err(err) = self.emit.call3(
			&JsValue::NULL,
			&JsValue::from_str(&channel_id.0),
			&JsValue::from_str(dir.wire_str()),
			&frame,
		) {
			web_sys::console::error_1(&err);
		}
	}
}

struct WasmPlatform {
	bridge: SendWrapper<Arc<JsBridge>>,
}

impl WasmPlatform {
	fn from_callbacks(callbacks: &JsValue) -> Result<Arc<Self>, JsValue> {
		let bridge = Arc::new(JsBridge::from_js(callbacks)?);
		Ok(Arc::new(Self { bridge: SendWrapper::new(bridge) }))
	}

	fn chat(self: &Arc<Self>) -> Option<Arc<dyn ChatPlatform>> {
		self.bridge.has_chat().then(|| self.clone() as Arc<dyn ChatPlatform>)
	}

	fn contacts(self: &Arc<Self>) -> Option<Arc<dyn ContactsPlatform>> {
		self.bridge.has_contacts().then(|| self.clone() as Arc<dyn ContactsPlatform>)
	}

	fn install_on<Role>(
		self: &Arc<Self>,
		runtime: &HostRuntime<Role>,
		callbacks: &JsValue,
	) -> Result<(), JsValue> {
		if self.bridge.has_permission_status() {
			runtime.set_permission_status_host(self.clone());
		}
		if self.bridge.has_pocket() {
			runtime.set_pocket_platform(self.clone());
		}
		if self.bridge.has_game() {
			runtime.set_game_platform(self.clone());
		}
		if self.bridge.has_scanner() {
			runtime.set_scanner_platform(self.clone());
		}
		install_worker_controller(runtime.worker_ledger(), callbacks)
	}
}

#[async_trait::async_trait]
impl ChainProvider for WasmPlatform {
	async fn connect(
		&self,
		genesis_hash: [u8; 32],
	) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
<<<<<<< ours
		let chain_connect = self.bridge.chain_connect.clone();
		let chain_connect = SendWrapper::new(chain_connect);
		SendWrapper::new(async move {
			let (response_tx, response_rx) = mpsc::unbounded::<String>();
			let responses_close = response_tx.clone();
			let on_response = Closure::wrap(Box::new(move |json: JsValue| {
				// The host must hand back JSON-RPC frames as strings. Drop (and
				// log) non-string values rather than forwarding an empty frame
				// that would desync request/response correlation.
				match json.as_string() {
					Some(s) => {
						let _ = response_tx.unbounded_send(s);
					},
					None => web_sys::console::error_1(&JsValue::from_str(
						"chainConnect onResponse expected a JSON string; dropping non-string value",
					)),
				}
			}) as Box<dyn FnMut(JsValue)>);

			let genesis_arg = JsValue::from_str(&format!("0x{}", hex::encode(genesis_hash)));
			let returned = chain_connect
				.call2(&JsValue::NULL, &genesis_arg, on_response.as_ref().unchecked_ref())
				.map_err(|err| host_error(js_to_string(err)))?;
			let resolved = await_optional_promise(returned).await.map_err(host_error)?;
			if resolved.is_null() || resolved.is_undefined() {
				return Err(host_error("chainConnect returned no connection".into()));
			}
			let send_fn = Reflect::get(&resolved, &JsValue::from_str("send"))
				.map_err(|_| host_error("chainConnect must return { send, close }".into()))?
				.dyn_into::<Function>()
				.map_err(|_| host_error("chainConnect.send must be a function".into()))?;
			let close_fn = Reflect::get(&resolved, &JsValue::from_str("close"))
				.map_err(|_| host_error("chainConnect.close must be a function".into()))?
				.dyn_into::<Function>()
				.map_err(|_| host_error("chainConnect.close must be a function".into()))?;

			Ok(Box::new(JsCallbackJsonRpcConnection {
				send_fn: SendWrapper::new(send_fn),
				close_fn: SendWrapper::new(close_fn),
				closed: AtomicBool::new(false),
				_on_response: SendWrapper::new(on_response),
				responses_close,
				response_rx: std::sync::Mutex::new(Some(response_rx)),
			}) as Box<dyn JsonRpcConnection>)
		})
||||||| base
		let chain_connect = self.bridge.chain_connect.clone();
		let chain_connect = SendWrapper::new(chain_connect);
		SendWrapper::new(async move {
			let (response_tx, response_rx) = mpsc::unbounded::<String>();
			let on_response = Closure::wrap(Box::new(move |json: JsValue| {
				// The host must hand back JSON-RPC frames as strings. Drop (and
				// log) non-string values rather than forwarding an empty frame
				// that would desync request/response correlation.
				match json.as_string() {
					Some(s) => {
						let _ = response_tx.unbounded_send(s);
					},
					None => web_sys::console::error_1(&JsValue::from_str(
						"chainConnect onResponse expected a JSON string; dropping non-string value",
					)),
				}
			}) as Box<dyn FnMut(JsValue)>);

			let genesis_arg = JsValue::from_str(&format!("0x{}", hex::encode(genesis_hash)));
			let returned = chain_connect
				.call2(&JsValue::NULL, &genesis_arg, on_response.as_ref().unchecked_ref())
				.map_err(|err| host_error(js_to_string(err)))?;
			let resolved = await_optional_promise(returned).await.map_err(host_error)?;
			if resolved.is_null() || resolved.is_undefined() {
				return Err(host_error("chainConnect returned no connection".into()));
			}
			let send_fn = Reflect::get(&resolved, &JsValue::from_str("send"))
				.map_err(|_| host_error("chainConnect must return { send, close }".into()))?
				.dyn_into::<Function>()
				.map_err(|_| host_error("chainConnect.send must be a function".into()))?;
			let close_fn = Reflect::get(&resolved, &JsValue::from_str("close"))
				.map_err(|_| host_error("chainConnect.close must be a function".into()))?
				.dyn_into::<Function>()
				.map_err(|_| host_error("chainConnect.close must be a function".into()))?;

			Ok(Box::new(JsCallbackJsonRpcConnection {
				send_fn: SendWrapper::new(send_fn),
				close_fn: SendWrapper::new(close_fn),
				closed: AtomicBool::new(false),
				_on_response: SendWrapper::new(on_response),
				response_rx: std::sync::Mutex::new(Some(response_rx)),
			}) as Box<dyn JsonRpcConnection>)
		})
=======
		connect_js_rpc(self.bridge.chain_connect.clone(), genesis_hash, None).await
	}
}

#[async_trait::async_trait]
impl HopProvider for WasmPlatform {
	async fn allowed_hop_endpoints(
		&self,
		bulletin_genesis_hash: [u8; 32],
	) -> Result<Vec<String>, v01::GenericError> {
		let encoded = invoke_bytes_return(
			&self.bridge.allowed_hop_endpoints,
			vec![Uint8Array::from(bulletin_genesis_hash.as_slice()).into()],
		)
>>>>>>> theirs
		.await
		.map_err(GenericError::from)?;
		decode_bytes(encoded, "encoded HOP endpoint list did not decode")
			.map_err(GenericError::from)
	}

	async fn connect_hop(
		&self,
		bulletin_genesis_hash: [u8; 32],
		endpoint: String,
	) -> Result<Box<dyn JsonRpcConnection>, v01::GenericError> {
		let allowed = self.allowed_hop_endpoints(bulletin_genesis_hash).await?;
		crate::platform::ensure_allowed_hop_endpoint(&endpoint, &allowed)?;
		connect_js_rpc(self.bridge.hop_connect.clone(), bulletin_genesis_hash, Some(endpoint))
			.await
			.map_err(|error| GenericError::from(error.to_string()))
	}
}

/// Keep callback closures alive until an asynchronous host open settles, even
/// when its Rust caller is cancelled. A late connection is closed, not leaked.
fn connect_js_rpc(
	connect: Function,
	genesis_hash: [u8; 32],
	endpoint: Option<String>,
) -> impl Future<Output = Result<Box<dyn JsonRpcConnection>, ProviderError>> + Send {
	SendWrapper::new(async move {
		let (result_tx, result_rx) = futures::channel::oneshot::channel();
		wasm_bindgen_futures::spawn_local(async move {
			let result = open_js_rpc(connect, genesis_hash, endpoint).await;
			if let Err(Ok(connection)) = result_tx.send(result) {
				connection.close();
			}
		});
		result_rx
			.await
			.map_err(|_| host_error("JSON-RPC connection open cancelled".into()))?
	})
}

async fn open_js_rpc(
	connect: Function,
	genesis_hash: [u8; 32],
	endpoint: Option<String>,
) -> Result<Box<dyn JsonRpcConnection>, ProviderError> {
	let private_rpc = endpoint.is_some();
	let (response_tx, response_rx) = mpsc::unbounded::<String>();
	let on_response_tx = response_tx.clone();
	let on_response = Closure::wrap(Box::new(move |json: JsValue| match json.as_string() {
		Some(json) => {
			let _ = on_response_tx.unbounded_send(json);
		},
		None => web_sys::console::error_1(&JsValue::from_str(
			"JSON-RPC onResponse expected a JSON string; dropping non-string value",
		)),
	}) as Box<dyn FnMut(JsValue)>);
	let on_closed_tx = response_tx.clone();
	let on_closed = Closure::wrap(Box::new(move || {
		on_closed_tx.close_channel();
	}) as Box<dyn FnMut()>);
	let mut args = vec![JsValue::from_str(&format!("0x{}", hex::encode(genesis_hash)))];
	if let Some(endpoint) = endpoint {
		args.push(JsValue::from_str(&endpoint));
	}
	args.push(on_response.as_ref().clone());
	args.push(on_closed.as_ref().clone());
	let returned = call_js_function(&connect, &args).map_err(host_error)?;
	let resolved = await_optional_promise(returned).await.map_err(host_error)?;
	if resolved.is_null() || resolved.is_undefined() {
		return Err(host_error("JSON-RPC provider returned no connection".into()));
	}
	let close_fn = Reflect::get(&resolved, &JsValue::from_str("close"))
		.map_err(|_| host_error("JSON-RPC connection must return { send, close }".into()))?
		.dyn_into::<Function>()
		.map_err(|_| host_error("JSON-RPC connection.close must be a function".into()))?;
	let send_fn = Reflect::get(&resolved, &JsValue::from_str("send"))
		.ok()
		.and_then(|send| send.dyn_into::<Function>().ok());
	let Some(send_fn) = send_fn else {
		let _ = close_fn.call0(&JsValue::NULL);
		return Err(host_error("JSON-RPC connection.send must be a function".into()));
	};
	Ok(Box::new(JsCallbackJsonRpcConnection {
		send_fn: SendWrapper::new(send_fn),
		close_fn: SendWrapper::new(close_fn),
		closed: AtomicBool::new(false),
		private_rpc,
		_on_response: SendWrapper::new(on_response),
		_on_closed: SendWrapper::new(on_closed),
		response_tx,
		response_rx: std::sync::Mutex::new(Some(response_rx)),
	}))
}

// Account, signing, and statement-store flows live in the Rust core itself.
// The JS bridge only carries callbacks for platform capabilities the core
// cannot satisfy alone; account authority is selected by the runtime.

struct JsSubscriptionStream<T> {
	rx: mpsc::UnboundedReceiver<T>,
	_send_item: SendWrapper<Closure<dyn FnMut(JsValue)>>,
	_send_error: SendWrapper<Closure<dyn FnMut(JsValue)>>,
	dispose: Option<SendWrapper<Function>>,
}

impl<T> Stream for JsSubscriptionStream<T> {
	type Item = T;

	fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
		Pin::new(&mut self.rx).poll_next(cx)
	}
}

impl<T> Drop for JsSubscriptionStream<T> {
	fn drop(&mut self) {
		if let Some(dispose) = self.dispose.take() {
			let _ = dispose.call0(&JsValue::NULL);
		}
	}
}

fn invoke_js_subscription<T>(
	fn_: &Function,
	payload: Option<JsValue>,
	parse_item: fn(JsValue) -> Result<T, String>,
) -> BoxStream<'static, Result<T, v01::GenericError>>
where
	T: Send + 'static,
{
	let (tx, rx) = mpsc::unbounded::<Result<T, v01::GenericError>>();
	let item_tx = tx.clone();
	let send_item = Closure::wrap(Box::new(move |value: JsValue| {
		let item = parse_item(value).map_err(Into::into);
		let _ = item_tx.unbounded_send(item);
	}) as Box<dyn FnMut(JsValue)>);
	let send_error = Closure::wrap(Box::new(move |value: JsValue| {
		let _ = tx.unbounded_send(Err(parse_generic_error(value)));
	}) as Box<dyn FnMut(JsValue)>);

	let call_result = match payload {
		Some(arg) => fn_.call3(
			&JsValue::NULL,
			&arg,
			send_item.as_ref().unchecked_ref(),
			send_error.as_ref().unchecked_ref(),
		),
		None => fn_.call2(
			&JsValue::NULL,
			send_item.as_ref().unchecked_ref(),
			send_error.as_ref().unchecked_ref(),
		),
	};

	let dispose = match call_result {
		Ok(value) if value.is_null() || value.is_undefined() => None,
		Ok(value) => match value.dyn_into::<Function>() {
			Ok(dispose) => Some(SendWrapper::new(dispose)),
			Err(_) => {
				return stream::once(async {
					Err("subscription callback must return a dispose function, null, or undefined"
						.to_string()
						.into())
				})
				.boxed();
			},
		},
		Err(err) => return stream::once(async { Err(js_to_string(err).into()) }).boxed(),
	};

	Box::pin(JsSubscriptionStream {
		rx,
		_send_item: SendWrapper::new(send_item),
		_send_error: SendWrapper::new(send_error),
		dispose,
	})
}

struct JsCallbackJsonRpcConnection {
	send_fn: SendWrapper<Function>,
	close_fn: SendWrapper<Function>,
	closed: AtomicBool,
	private_rpc: bool,
	/// Closure must outlive the connection so JS keeps a live ref to the
	/// response sink. Dropped together with the rest of the struct.
	_on_response: SendWrapper<Closure<dyn FnMut(JsValue)>>,
<<<<<<< ours
	/// Sender half of the responses channel, kept to end the stream when a
	/// send fails.
	responses_close: mpsc::UnboundedSender<String>,
||||||| base
=======
	_on_closed: SendWrapper<Closure<dyn FnMut()>>,
	response_tx: mpsc::UnboundedSender<String>,
>>>>>>> theirs
	response_rx: std::sync::Mutex<Option<mpsc::UnboundedReceiver<String>>>,
}

impl JsonRpcConnection for JsCallbackJsonRpcConnection {
	fn send(&self, request: String) {
		if self.closed.load(Ordering::Acquire) || self.response_tx.is_closed() {
			return;
		}
		let arg = JsValue::from_str(&request);
		if let Err(err) = self.send_fn.call1(&JsValue::NULL, &arg) {
<<<<<<< ours
			web_sys::console::error_1(&err);
			// The request is lost, so end the response stream and let the
			// client fail what it is still waiting on.
			self.responses_close.close_channel();
||||||| base
			web_sys::console::error_1(&err);
=======
			if self.private_rpc {
				web_sys::console::error_1(&JsValue::from_str("HOP send failed"));
			} else {
				web_sys::console::error_1(&err);
			}
>>>>>>> theirs
			self.close();
		}
	}

	/// Single-take: the response receiver is handed out exactly once. A second
	/// call yields an empty stream (and logs), since the channel has one
	/// consumer.
	fn responses(&self) -> BoxStream<'static, String> {
		let mut guard = self.response_rx.lock().unwrap();
		match guard.take() {
			Some(rx) => rx.boxed(),
			None => {
				web_sys::console::error_1(&JsValue::from_str(
					"JsCallbackJsonRpcConnection::responses() called more than once",
				));
				futures::stream::empty().boxed()
			},
		}
	}

	fn close(&self) {
		if self.closed.swap(true, Ordering::AcqRel) {
			return;
		}
		self.response_tx.close_channel();
		let _ = self.close_fn.call0(&JsValue::NULL);
	}
}

impl Drop for JsCallbackJsonRpcConnection {
	fn drop(&mut self) {
		self.close();
	}
}

fn host_error(reason: String) -> ProviderError {
	ProviderError::Host { reason }
}

fn parse_generic_error(value: JsValue) -> v01::GenericError {
	if let Some(reason) = value.as_string() {
		return reason.into();
	}
	if let Ok(reason) = Reflect::get(&value, &JsValue::from_str("reason")) &&
		let Some(reason) = reason.as_string()
	{
		return reason.into();
	}
	js_to_string(value).into()
}

/// Await the JS callback's return value if it's a Promise; pass other
/// values through unchanged. Every host callback resolves through this so
/// the JS side is free to be sync or async.
async fn await_optional_promise(returned: JsValue) -> Result<JsValue, String> {
	if returned.is_instance_of::<js_sys::Promise>() {
		let promise = returned.unchecked_into::<js_sys::Promise>();
		wasm_bindgen_futures::JsFuture::from(promise).await.map_err(js_to_string)
	} else {
		Ok(returned)
	}
}

fn call_js_function(fn_: &Function, args: &[JsValue]) -> Result<JsValue, String> {
	let js_args = Array::new();
	for arg in args {
		js_args.push(arg);
	}
	fn_.apply(&JsValue::NULL, &js_args).map_err(js_to_string)
}

fn invoke_unit(
	fn_: &Function,
	args: Vec<JsValue>,
) -> impl Future<Output = Result<(), String>> + Send {
	let fn_ = fn_.clone();
	SendWrapper::new(async move {
		let returned = call_js_function(&fn_, &args)?;
		await_optional_promise(returned).await.map(|_| ())
	})
}

fn invoke_bool(
	fn_: &Function,
	args: Vec<JsValue>,
) -> impl Future<Output = Result<bool, String>> + Send {
	let fn_ = fn_.clone();
	SendWrapper::new(async move {
		let returned = call_js_function(&fn_, &args)?;
		let resolved = await_optional_promise(returned).await?;
		// A non-boolean resolved value is a host contract violation; surface it
		// rather than silently masking it as `false` (which would read as a
		// denial / unsupported and hide the host bug).
		resolved
			.as_bool()
			.ok_or_else(|| "callback must resolve to a boolean".to_string())
	})
}

fn invoke_bytes_return(
	fn_: &Function,
	args: Vec<JsValue>,
) -> impl Future<Output = Result<Vec<u8>, String>> + Send {
	let fn_ = fn_.clone();
	SendWrapper::new(async move {
		let returned = call_js_function(&fn_, &args)?;
		let resolved = await_optional_promise(returned).await?;
		resolved
			.dyn_into::<Uint8Array>()
			.map(|array| array.to_vec())
			.map_err(|_| "callback must resolve to Uint8Array".to_string())
	})
}

fn invoke_optional_bytes_return(
	fn_: &Function,
	args: Vec<JsValue>,
	expected: &'static str,
) -> impl Future<Output = Result<Option<Vec<u8>>, String>> + Send {
	let fn_ = fn_.clone();
	SendWrapper::new(async move {
		let returned = call_js_function(&fn_, &args)?;
		let resolved = await_optional_promise(returned).await?;
		if resolved.is_null() || resolved.is_undefined() {
			return Ok(None);
		}
		resolved
			.dyn_into::<Uint8Array>()
			.map(|array| Some(array.to_vec()))
			.map_err(|_| expected.to_string())
	})
}

fn invoke_optional_string_return(
	fn_: &Function,
	args: Vec<JsValue>,
) -> impl Future<Output = Result<Option<String>, String>> + Send {
	let fn_ = fn_.clone();
	SendWrapper::new(async move {
		let returned = call_js_function(&fn_, &args)?;
		let resolved = await_optional_promise(returned).await?;
		if resolved.is_null() || resolved.is_undefined() {
			return Ok(None);
		}
		resolved
			.as_string()
			.map(Some)
			.ok_or_else(|| "callback must resolve to string, null or undefined".to_string())
	})
}

fn decode_bytes<T: Decode>(bytes: Vec<u8>, message: &str) -> Result<T, String> {
	T::decode(&mut bytes.as_slice()).map_err(|_| message.to_string())
}

fn decode_js_item<T: Decode>(value: JsValue, label: &str) -> Result<T, String> {
	let bytes = value
		.dyn_into::<Uint8Array>()
		.map_err(|_| format!("{label} item must be Uint8Array"))?
		.to_vec();
	decode_bytes(bytes, &format!("encoded {label} item did not decode"))
}

fn parse_optional_bytes_item(value: JsValue) -> Result<Option<Vec<u8>>, String> {
	if value.is_null() || value.is_undefined() {
		return Ok(None);
	}
	value
		.dyn_into::<Uint8Array>()
		.map(|array| Some(array.to_vec()))
		.map_err(|_| "optional bytes item must be Uint8Array, null, or undefined".to_string())
}

fn js_to_string(value: JsValue) -> String {
	value
		.as_string()
		.or_else(|| value.dyn_ref::<js_sys::Error>().map(|err| err.message().into()))
		.unwrap_or_else(|| format!("{value:?}"))
}

fn get_function(callbacks: &JsValue, name: &str) -> Result<Function, JsValue> {
	let value = Reflect::get(callbacks, &JsValue::from_str(name))?;
	value
		.dyn_into::<Function>()
		.map_err(|_| JsValue::from_str(&format!("callbacks.{name} must be a function")))
}

fn get_optional_function(callbacks: &JsValue, name: &str) -> Result<Option<Function>, JsValue> {
	let value = Reflect::get(callbacks, &JsValue::from_str(name))?;
	if value.is_null() || value.is_undefined() {
		return Ok(None);
	}
	value
		.dyn_into::<Function>()
		.map(Some)
		.map_err(|_| JsValue::from_str(&format!("callbacks.{name} must be a function")))
}

/// Callback defaults are built from Rust closures rather than from source text:
/// `Function::new_no_args` compiles a string the way `eval` does, which a
/// Content-Security-Policy without `unsafe-eval` blocks even where it still
/// allows WebAssembly. They run at startup for every host, so a source-string
/// stub would keep the whole runtime from starting, not just the capability it
/// stands in for.
fn noop_function() -> Function {
	Closure::<dyn Fn()>::new(|| {}).into_js_value().unchecked_into()
}

fn absent_optional_callback() -> Function {
	Closure::<dyn Fn() -> JsValue>::new(|| JsValue::UNDEFINED)
		.into_js_value()
		.unchecked_into()
}

/// Stand-in for a callback of an optional capability the host left out. The
/// core only holds an adapter for a capability the bridge reports as present,
/// so this is never invoked; it throws rather than returning a value the
/// decoder would misread.
fn missing_callback(name: &str) -> Function {
	let message = format!("host callback {name} is not implemented");
	Closure::<dyn Fn() -> Result<(), JsValue>>::new(move || Err(JsValue::from_str(&message)))
		.into_js_value()
		.unchecked_into()
}

fn runtime_config_from_js(
	value: &JsValue,
	stack: Stack,
) -> Result<(PairingHostConfig, ProductContext), JsValue> {
	let host_config = pairing_host_config_from_js(value, stack)?;
	let product = product_context_from_js(value)?;
	Ok((host_config, product))
}

/// Refuses a missing host config before anything reads it.
fn require_host_config(value: &JsValue) -> Result<(), JsValue> {
	if value.is_null() || value.is_undefined() {
		return Err(JsValue::from_str("hostConfig is required"));
	}
	Ok(())
}

fn pairing_host_config_from_js(
	value: &JsValue,
	stack: Stack,
) -> Result<PairingHostConfig, JsValue> {
	let host = get_required_object(value, "host", "runtimeConfig.host")?;
	let platform = get_optional_object(value, "platform", "runtimeConfig.platform")?;
	let pairing = get_required_object(value, "pairing", "runtimeConfig.pairing")?;

	PairingHostConfig::new(
		HostInfo {
			name: get_required_string_at(&host, "name", "runtimeConfig.host.name")?,
			icon: get_optional_string_at(&host, "icon", "runtimeConfig.host.icon")?,
			version: get_optional_string_at(&host, "version", "runtimeConfig.host.version")?,
			platform: host_platform_from_js(get_optional_string_at(
				&host,
				"platform",
				"runtimeConfig.host.platform",
			)?)?,
		},
		PlatformInfo {
			kind: platform
				.as_ref()
				.map(|p| get_optional_string_at(p, "type", "runtimeConfig.platform.type"))
				.transpose()?
				.flatten(),
			version: platform
				.as_ref()
				.map(|p| get_optional_string_at(p, "version", "runtimeConfig.platform.version"))
				.transpose()?
				.flatten(),
		},
		stack,
		get_required_string_at(&pairing, "deeplinkScheme", "runtimeConfig.pairing.deeplinkScheme")?,
	)
	.map_err(runtime_config_validation_to_js)
}

/// Parse the optional `runtimeConfig.host.platform` category. Hosts that do
/// not declare one report `Unknown` to products.
fn host_platform_from_js(value: Option<String>) -> Result<HostPlatform, JsValue> {
	match value.as_deref() {
		None => Ok(HostPlatform::Unknown),
		Some("Web") => Ok(HostPlatform::Web),
		Some("Android") => Ok(HostPlatform::Android),
		Some("Ios") => Ok(HostPlatform::Ios),
		Some("Desktop") => Ok(HostPlatform::Desktop),
		Some("Cli") => Ok(HostPlatform::Cli),
		Some("Unknown") => Ok(HostPlatform::Unknown),
		Some(other) => Err(JsValue::from_str(&format!(
			"runtimeConfig.host.platform must be one of Web, Android, Ios, Desktop, Cli, or Unknown, got {other:?}"
		))),
	}
}

#[cfg(feature = "wasm-signing-host")]
fn signing_host_config_from_js(
	value: &JsValue,
	stack: Stack,
) -> Result<SigningHostConfig, JsValue> {
	let host = get_required_object(value, "host", "runtimeConfig.host")?;
	let platform = get_optional_object(value, "platform", "runtimeConfig.platform")?;
<<<<<<< ours
	SigningHostConfig::new(
||||||| base
	let people = get_required_object(value, "people", "runtimeConfig.people")?;
	let bulletin = get_required_object(value, "bulletin", "runtimeConfig.bulletin")?;
	let asset_hub = get_required_object(value, "assetHub", "runtimeConfig.assetHub")?;
	let network_suffix =
		get_required_string_at(value, "networkSuffix", "runtimeConfig.networkSuffix")?;

	SigningHostConfig::new(
=======
	let people = get_required_object(value, "people", "runtimeConfig.people")?;
	let bulletin = get_required_object(value, "bulletin", "runtimeConfig.bulletin")?;
	let asset_hub = get_required_object(value, "assetHub", "runtimeConfig.assetHub")?;
	let network_suffix =
		get_required_string_at(value, "networkSuffix", "runtimeConfig.networkSuffix")?;

	let mut config = SigningHostConfig::new(
>>>>>>> theirs
		HostInfo {
			name: get_required_string_at(&host, "name", "runtimeConfig.host.name")?,
			icon: get_optional_string_at(&host, "icon", "runtimeConfig.host.icon")?,
			version: get_optional_string_at(&host, "version", "runtimeConfig.host.version")?,
			platform: host_platform_from_js(get_optional_string_at(
				&host,
				"platform",
				"runtimeConfig.host.platform",
			)?)?,
		},
		PlatformInfo {
			kind: platform
				.as_ref()
				.map(|p| get_optional_string_at(p, "type", "runtimeConfig.platform.type"))
				.transpose()?
				.flatten(),
			version: platform
				.as_ref()
				.map(|p| get_optional_string_at(p, "version", "runtimeConfig.platform.version"))
				.transpose()?
				.flatten(),
		},
		stack,
	)
	.map_err(runtime_config_validation_to_js)?;
	config.coinage_instance_id =
		get_optional_u32_at(value, "coinageInstanceId", "runtimeConfig.coinageInstanceId")?;
	Ok(config)
}

fn product_context_from_js(value: &JsValue) -> Result<ProductContext, JsValue> {
	if value.is_null() || value.is_undefined() {
		return Err(JsValue::from_str("product is required"));
	}
	let raw_product_id = get_required_string_at(value, "productId", "runtimeConfig.productId")?;
	let execution_kind =
		match get_optional_string_at(value, "executionKind", "runtimeConfig.executionKind")?
			.as_deref()
		{
			None | Some("App") => ExecutableKind::App,
			Some("Widget") => ExecutableKind::Widget,
			Some("Worker") => ExecutableKind::Worker,
			Some(other) => {
				return Err(JsValue::from_str(&format!(
					"runtimeConfig.executionKind must be App, Widget or Worker, got {other:?}"
				)));
			},
		};
	let product_id = raw_product_id
		.parse::<ProductId>()
		.map_err(|error| runtime_config_validation_to_js(error.into()))?;
	Ok(ProductContext::new_with_execution(product_id, execution_kind))
}

fn runtime_config_field_to_js(field: &str) -> &str {
	match field {
		"host_info.name" => "host.name",
		"pairing_deeplink_scheme" => "pairing.deeplinkScheme",
		other => other,
	}
}

fn runtime_config_validation_to_js(err: RuntimeConfigValidationError) -> JsValue {
	match err {
		RuntimeConfigValidationError::EmptyField { field } => JsValue::from_str(&format!(
			"runtimeConfig.{} must not be empty",
			runtime_config_field_to_js(field)
		)),
		RuntimeConfigValidationError::InvalidHostIcon { source } => JsValue::from_str(&format!(
			"runtimeConfig.host.icon must be an absolute HTTPS URL: {source}"
		)),
		RuntimeConfigValidationError::InsecureHostIcon { scheme } => JsValue::from_str(&format!(
			"runtimeConfig.host.icon must use https scheme, got {scheme:?}"
		)),
		RuntimeConfigValidationError::InvalidDeeplinkScheme { scheme } => JsValue::from_str(
			&format!("runtimeConfig.pairing.deeplinkScheme must not include ://, got {scheme:?}"),
		),
		RuntimeConfigValidationError::InvalidProductId(ProductIdError::Empty) => {
			JsValue::from_str("runtimeConfig.productId must not be empty")
		},
		RuntimeConfigValidationError::InvalidProductId(ProductIdError::Invalid { input }) => {
			JsValue::from_str(&format!(
				"runtimeConfig.productId must be a dotNS or localhost product identifier, got {input:?}"
			))
		},
		// By length, never by value: an id that trips this is unbounded in
		// size, and this string reaches the product's console.
		RuntimeConfigValidationError::InvalidProductId(ProductIdError::TooLong {
			limit,
			actual,
		}) => JsValue::from_str(&format!(
			"runtimeConfig.productId must be at most {limit} bytes, got {actual}"
		)),
	}
}

fn get_required_object(value: &JsValue, name: &str, path: &str) -> Result<JsValue, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Err(JsValue::from_str(&format!("{path} is required")));
	}
	if !property.is_object() {
		return Err(JsValue::from_str(&format!("{path} must be an object")));
	}
	Ok(property)
}

fn get_optional_object(
	value: &JsValue,
	name: &str,
	path: &str,
) -> Result<Option<JsValue>, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Ok(None);
	}
	if !property.is_object() {
		return Err(JsValue::from_str(&format!("{path} must be an object")));
	}
	Ok(Some(property))
}

fn get_optional_string_at(
	value: &JsValue,
	name: &str,
	path: &str,
) -> Result<Option<String>, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Ok(None);
	}
	property
		.as_string()
		.map(Some)
		.ok_or_else(|| JsValue::from_str(&format!("{path} must be a string")))
}

<<<<<<< ours
fn get_optional_bool_at(value: &JsValue, name: &str, path: &str) -> Result<Option<bool>, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Ok(None);
	}
	property
		.as_bool()
		.map(Some)
		.ok_or_else(|| JsValue::from_str(&format!("{path} must be a boolean")))
||||||| base
=======
#[cfg(feature = "wasm-signing-host")]
fn get_optional_u32_at(value: &JsValue, name: &str, path: &str) -> Result<Option<u32>, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Ok(None);
	}
	property
		.as_f64()
		.filter(|number| {
			number.is_finite() && number.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(number)
		})
		.map(|number| Some(number as u32))
		.ok_or_else(|| JsValue::from_str(&format!("{path} must be an unsigned 32-bit integer")))
>>>>>>> theirs
}

fn get_required_string_at(value: &JsValue, name: &str, path: &str) -> Result<String, JsValue> {
	get_optional_string_at(value, name, path)?
		.ok_or_else(|| JsValue::from_str(&format!("{path} is required")))
}

#[cfg(feature = "test-host")]
fn get_optional_bytes32_at(
	value: &JsValue,
	name: &str,
	path: &str,
) -> Result<Option<[u8; 32]>, JsValue> {
	let property = Reflect::get(value, &JsValue::from_str(name))?;
	if property.is_null() || property.is_undefined() {
		return Ok(None);
	}
	if let Some(hex) = property.as_string() {
		return parse_hex32(&hex)
			.map(Some)
			.map_err(|reason| JsValue::from_str(&format!("{path}: {reason}")));
	}
	let array = property
		.dyn_into::<Uint8Array>()
		.map_err(|_| JsValue::from_str(&format!("{path} must be hex or Uint8Array")))?;
	let bytes = array.to_vec();
	bytes.try_into().map(Some).map_err(|bytes: Vec<u8>| {
		JsValue::from_str(&format!("{path} must be exactly 32 bytes, got {}", bytes.len()))
	})
}

#[cfg(feature = "test-host")]
fn get_required_bytes32_at(value: &JsValue, name: &str, path: &str) -> Result<[u8; 32], JsValue> {
	get_optional_bytes32_at(value, name, path)?
		.ok_or_else(|| JsValue::from_str(&format!("{path} is required")))
}

#[cfg(feature = "test-host")]
fn parse_hex32(value: &str) -> Result<[u8; 32], String> {
	let raw = value.strip_prefix("0x").unwrap_or(value);
	if raw.len() != 64 {
		return Err(format!("expected 32-byte hex string, got {} hex chars", raw.len()));
	}
	let bytes = hex::decode(raw).map_err(|_| "invalid hex".to_string())?;
	bytes
		.try_into()
		.map_err(|bytes: Vec<u8>| format!("expected 32 bytes, got {}", bytes.len()))
}

fn decode_permission_authorization_request(
	payload: &[u8],
) -> Result<PermissionAuthorizationRequest, JsValue> {
	PermissionAuthorizationRequest::decode(&mut &*payload).map_err(|err| {
		JsValue::from_str(&format!("permission authorization request did not decode: {err}"))
	})
}

fn decode_permission_authorization_requests(
	payloads: &Array,
) -> Result<Vec<PermissionAuthorizationRequest>, JsValue> {
	let mut requests = Vec::with_capacity(payloads.length() as usize);
	for payload in payloads.iter() {
		let payload = payload
			.dyn_into::<Uint8Array>()
			.map_err(|_| JsValue::from_str("permission authorization request must be bytes"))?;
		requests.push(decode_permission_authorization_request(&payload.to_vec())?);
	}
	Ok(requests)
}

fn permission_authorization_status_to_js(status: PermissionAuthorizationStatus) -> JsValue {
	JsValue::from_str(match status {
		PermissionAuthorizationStatus::NotDetermined => "NotDetermined",
		PermissionAuthorizationStatus::Denied => "Denied",
		PermissionAuthorizationStatus::Authorized => "Authorized",
	})
}

fn permission_authorization_status_from_js(
	status: &str,
) -> Result<PermissionAuthorizationStatus, JsValue> {
	match status {
		"NotDetermined" => Ok(PermissionAuthorizationStatus::NotDetermined),
		"Denied" => Ok(PermissionAuthorizationStatus::Denied),
		"Authorized" => Ok(PermissionAuthorizationStatus::Authorized),
		other => {
			Err(JsValue::from_str(&format!("unknown permission authorization status: {other}")))
		},
	}
}

async fn permission_authorization_status<Role: HostRole>(
	runtime: &HostRuntime<Role>,
	product_id: &str,
	payload: &[u8],
) -> Result<JsValue, JsValue> {
	let request = decode_permission_authorization_request(payload)?;
	let status = runtime
		.permission_authorization_status(&product_id_from_js(product_id)?, request)
		.await?;
	Ok(permission_authorization_status_to_js(status))
}

async fn permission_authorization_statuses<Role: HostRole>(
	runtime: &HostRuntime<Role>,
	product_id: &str,
	payloads: &Array,
) -> Result<Array, JsValue> {
	let requests = decode_permission_authorization_requests(payloads)?;
	let statuses = runtime
		.permission_authorization_statuses(&product_id_from_js(product_id)?, requests)
		.await?;
	Ok(statuses.into_iter().map(permission_authorization_status_to_js).collect())
}

async fn set_permission_authorization_status<Role: HostRole>(
	runtime: &HostRuntime<Role>,
	product_id: &str,
	payload: &[u8],
	status: &str,
) -> Result<(), JsValue> {
	let request = decode_permission_authorization_request(payload)?;
	let status = permission_authorization_status_from_js(status)?;
	runtime
		.set_permission_authorization_status(&product_id_from_js(product_id)?, request, status)
		.await
		.map_err(Into::into)
}

impl From<GenericError> for JsValue {
	fn from(error: GenericError) -> Self {
		JsValue::from_str(&error.reason)
	}
}

/// Parse a product id the host passed, rejecting with the reason the way the
/// runtime's own errors do.
fn product_id_from_js(product_id: &str) -> Result<ProductId, JsValue> {
	product_id
		.parse::<ProductId>()
		.map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Validate and normalize an identifier before the host stores it.
#[wasm_bindgen(js_name = parseProductId)]
pub fn parse_product_id_for_wasm(value: &str) -> Result<String, JsValue> {
	product_id_from_js(value).map(Into::into)
}

struct WasmCoreInner {
	core: ProductRuntime,
	dispose_fn: SendWrapper<Function>,
	disposed: Cell<bool>,
	disposing: Cell<bool>,
}

<<<<<<< ours
||||||| base
struct WasmPlatformAdapters {
	platform: Arc<WasmPlatform>,
	chat_platform: Option<Arc<dyn ChatPlatform>>,
	contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	status_host: Option<Arc<dyn PermissionStatusHost>>,
	pocket_platform: Option<Arc<dyn PocketPlatform>>,
	game_platform: Option<Arc<dyn GamePlatform>>,
	scanner_platform: Option<Arc<dyn ScannerPlatform>>,
}

/// Build the platform and the optional capability adapters supplied by the host.
fn wasm_platform(bridge: Arc<JsBridge>) -> WasmPlatformAdapters {
	let has_chat = bridge.has_chat();
	let has_contacts = bridge.has_contacts();
	let has_permission_status = bridge.has_permission_status();
	let has_pocket = bridge.has_pocket();
	let has_game = bridge.has_game();
	let has_scanner = bridge.has_scanner();
	let platform = Arc::new(WasmPlatform::new(bridge));
	let chat = has_chat.then(|| platform.clone() as Arc<dyn ChatPlatform>);
	let contacts = has_contacts.then(|| platform.clone() as Arc<dyn ContactsPlatform>);
	let status = has_permission_status.then(|| platform.clone() as Arc<dyn PermissionStatusHost>);
	let pocket = has_pocket.then(|| platform.clone() as Arc<dyn PocketPlatform>);
	let game = has_game.then(|| platform.clone() as Arc<dyn GamePlatform>);
	let scanner = has_scanner.then(|| platform.clone() as Arc<dyn ScannerPlatform>);
	WasmPlatformAdapters {
		platform,
		chat_platform: chat,
		contacts_platform: contacts,
		status_host: status,
		pocket_platform: pocket,
		game_platform: game,
		scanner_platform: scanner,
	}
}

=======
struct WasmPlatformAdapters {
	platform: Arc<WasmPlatform>,
	chat_platform: Option<Arc<dyn ChatPlatform>>,
	contacts_platform: Option<Arc<dyn ContactsPlatform>>,
	status_host: Option<Arc<dyn PermissionStatusHost>>,
	pocket_platform: Option<Arc<dyn PocketPlatform>>,
	profile_platform: Option<Arc<dyn ProfilePlatform>>,
	#[cfg(feature = "wasm-signing-host")]
	identity_backend_host: Option<Arc<dyn IdentityBackendHost>>,
	#[cfg(feature = "wasm-signing-host")]
	native_wallet: Option<Arc<dyn CoinageWalletHost>>,
	game_platform: Option<Arc<dyn GamePlatform>>,
	scanner_platform: Option<Arc<dyn ScannerPlatform>>,
}

/// Build the platform and the optional capability adapters supplied by the host.
fn wasm_platform(bridge: Arc<JsBridge>) -> WasmPlatformAdapters {
	let has_chat = bridge.has_chat();
	let has_contacts = bridge.has_contacts();
	let has_permission_status = bridge.has_permission_status();
	let has_pocket = bridge.has_pocket();
	let has_profile = bridge.has_profile();
	#[cfg(feature = "wasm-signing-host")]
	let has_identity_backend = bridge.has_identity_backend();
	#[cfg(feature = "wasm-signing-host")]
	let has_native_wallet = bridge.has_coinage_wallet();
	let has_game = bridge.has_game();
	let has_scanner = bridge.has_scanner();
	let platform = Arc::new(WasmPlatform::new(bridge));
	let chat = has_chat.then(|| platform.clone() as Arc<dyn ChatPlatform>);
	let contacts = has_contacts.then(|| platform.clone() as Arc<dyn ContactsPlatform>);
	let status = has_permission_status.then(|| platform.clone() as Arc<dyn PermissionStatusHost>);
	let pocket = has_pocket.then(|| platform.clone() as Arc<dyn PocketPlatform>);
	let profile = has_profile.then(|| platform.clone() as Arc<dyn ProfilePlatform>);
	#[cfg(feature = "wasm-signing-host")]
	let identity_backend =
		has_identity_backend.then(|| platform.clone() as Arc<dyn IdentityBackendHost>);
	#[cfg(feature = "wasm-signing-host")]
	let native_wallet = has_native_wallet.then(|| platform.clone() as Arc<dyn CoinageWalletHost>);
	let game = has_game.then(|| platform.clone() as Arc<dyn GamePlatform>);
	WasmPlatformAdapters {
		platform: platform.clone(),
		chat_platform: chat,
		contacts_platform: contacts,
		status_host: status,
		pocket_platform: pocket,
		profile_platform: profile,
		#[cfg(feature = "wasm-signing-host")]
		identity_backend_host: identity_backend,
		#[cfg(feature = "wasm-signing-host")]
		native_wallet,
		game_platform: game,
		scanner_platform: has_scanner.then(|| platform.clone() as Arc<dyn ScannerPlatform>),
	}
}

fn connection_adapters_from_js(
	callbacks: Option<&JsValue>,
) -> Result<Option<crate::host_core::ConnectionAdapters>, JsValue> {
	let Some(callbacks) = callbacks.filter(|value| !value.is_null() && !value.is_undefined())
	else {
		return Ok(None);
	};
	let WasmPlatformAdapters {
		platform,
		chat_platform,
		contacts_platform,
		status_host,
		pocket_platform,
		profile_platform,
		game_platform,
		scanner_platform,
		..
	} = wasm_platform(Arc::new(JsBridge::from_js(callbacks)?));
	Ok(Some(crate::host_core::ConnectionAdapters {
		platform,
		chat_platform,
		contacts_platform,
		permission_status: status_host,
		// One-use grants belong to this execution, not the shared host.
		permission_grants: Arc::default(),
		pocket_platform,
		profile_platform,
		game_platform,
		scanner_platform,
		expanded_card: None,
		chat: Arc::new(crate::runtime::ActionChannel::chat()),
		renderer: Arc::new(crate::runtime::ActionChannel::renderer()),
	}))
}

>>>>>>> theirs
/// Forwards every worker transition request to the host's
/// `requestWorkerTransition(productId, transition)` callback, and a worker
/// that keeps crashing to its optional `workerCrashing(productId, crashes)`.
struct WasmWorkerController {
	request: SendWrapper<Function>,
	crashing: Option<SendWrapper<Function>>,
}

impl crate::host_logic::worker::WorkerController for WasmWorkerController {
	fn request_worker_transition(&self, product_id: &ProductId, transition: WorkerTransition) {
		let name = match transition {
			WorkerTransition::Start => "Start",
			WorkerTransition::Stop => "Stop",
		};
		let _ = self.request.call2(
			&JsValue::NULL,
			&JsValue::from_str(product_id.as_str()),
			&JsValue::from_str(name),
		);
	}

	fn worker_crashing(&self, product_id: &ProductId, crashes: u32) {
		if let Some(crashing) = &self.crashing {
			let _ = crashing.call2(
				&JsValue::NULL,
				&JsValue::from_str(product_id.as_str()),
				&JsValue::from(crashes),
			);
		}
	}
}

/// Install the host's `requestWorkerTransition` callback as `ledger`'s controller.
/// Required: a host that omits it would never learn that a worker is wanted.
fn install_worker_controller(
	ledger: &crate::host_logic::worker::WorkerLedger,
	callbacks: &JsValue,
) -> Result<(), JsValue> {
	let request = get_function(callbacks, "requestWorkerTransition")?;
	let crashing = get_optional_function(callbacks, "workerCrashing")?;
	assert!(
		ledger.install_worker_controller(Arc::new(WasmWorkerController {
			request: SendWrapper::new(request),
			crashing: crashing.map(SendWrapper::new),
		})),
		"a freshly built runtime installs its worker controller once"
	);
	Ok(())
}

<<<<<<< ours
fn acquire_worker<Role>(runtime: &HostRuntime<Role>, product_id: &str) {
	if let Some(product_id) = worker_reference_id(product_id) {
		runtime.worker_ledger().acquire(&product_id);
	}
}

fn release_worker<Role>(runtime: &HostRuntime<Role>, product_id: &str) {
	if let Some(product_id) = worker_reference_id(product_id) {
		runtime.worker_ledger().release(&product_id);
	}
}

fn worker_reference_id(product_id: &str) -> Option<ProductId> {
	product_id
		.parse()
		.inspect_err(
			|error| tracing::warn!(%error, "worker reference for an id that is not a product id"),
		)
		.ok()
}

fn worker_exited<Role>(runtime: &HostRuntime<Role>, product_id: &str) {
	match product_id.parse::<ProductId>() {
		Ok(product_id) => runtime.worker_exited(&product_id),
		Err(error) => tracing::warn!(%error, "worker exit for an id that is not a product id"),
	}
||||||| base
=======
fn receiving_error_to_js(error: crate::latest::HostNotificationReceivingError) -> JsValue {
	js_sys::Error::new(&format!("background receiving: {error:?}")).into()
>>>>>>> theirs
}

/// JS-callable handle to a long-lived pairing-host runtime shared by product
/// cores.
#[wasm_bindgen]
pub struct WasmPairingHostRuntime {
	runtime: HostRuntime<PairingHost>,
	/// The refresh of the stack's descriptor, or `None` for a test stack.
	stack_refresh: Option<StackRefresh>,
}

#[wasm_bindgen]
impl WasmPairingHostRuntime {
	/// All durable registrations as SCALE `Vec<ReceivingRegistration>`.
	#[wasm_bindgen(js_name = receivingPending)]
	pub async fn receiving_pending(&self) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.pending()
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Acknowledge the exact durable local revision synchronized by transport.
	#[wasm_bindgen(js_name = receivingSynchronized)]
	pub async fn receiving_synchronized(
		&self,
		product_id: String,
		revision: u64,
	) -> Result<bool, JsValue> {
		self.runtime
			.receiving()
			.synchronized(&product_id, revision)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Verify source chain/channel/topics and all candidates; returns SCALE `Vec<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingIngest)]
	pub async fn receiving_ingest(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		actual_channel: String,
		actual_topics: Vec<String>,
		frame: Vec<u8>,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.ingest(
				&product_id,
				revision,
				watch_id,
				actual_genesis,
				actual_channel,
				actual_topics,
				frame,
			)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Authenticate a raw SCALE statement; returns SCALE `Vec<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingIngestStatement)]
	pub async fn receiving_ingest_statement(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		statement: Vec<u8>,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.ingest_statement(&product_id, revision, watch_id, actual_genesis, statement)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Reserve display after grace and revalidation; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingPrepareDisplay)]
	pub async fn receiving_prepare_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.prepare_display(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Validate a click without enqueueing activation; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingValidateActivation)]
	pub async fn receiving_validate_activation(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.validate_activation(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Confirm actual platform display, not ingestion or transport acknowledgement.
	#[wasm_bindgen(js_name = receivingConfirmDisplay)]
	pub async fn receiving_confirm_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.confirm_display(&product_id, revision, event_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Clear a reservation only after explicit platform display failure.
	#[wasm_bindgen(js_name = receivingCancelDisplay)]
	pub async fn receiving_cancel_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.cancel_display(&product_id, revision, event_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Resolve a click under current authority; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingActivate)]
	pub async fn receiving_activate(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.activate(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Revoke locally without waiting for remote transport.
	#[wasm_bindgen(js_name = receivingRevoke)]
	pub async fn receiving_revoke(&self, product_id: String) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.revoke(&product_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Queue synchronization after durable provider-token rotation.
	#[wasm_bindgen(js_name = receivingMarkTransportChanged)]
	pub async fn receiving_mark_transport_changed(
		&self,
		product_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.mark_transport_changed(&product_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Keep preimage submissions in the core instead of the Bulletin chain.
	///
	/// For a test host whose wallet answers allowances in-page: the Bulletin
	/// allowance it hands out was never authorized on chain, so a real `store`
	/// would be refused at dry-run. The product gets the content key back and
	/// reads the value from the core's lookup cache, as after a landed
	/// submission. A refused Bulletin allowance still refuses the submission.
	#[cfg(feature = "test-host")]
	#[wasm_bindgen(js_name = setSubmitPreimagesLocally)]
	pub fn set_submit_preimages_locally(&self, local: bool) {
		self.runtime.set_submit_preimages_locally(local);
	}

	/// Build a shared runtime from host-level platform callbacks and host
	/// config. Resolves once the core has read its stack record from the
	/// host's core storage, or after a few seconds without it.
	pub async fn create(
		callbacks: JsValue,
		host_config: JsValue,
	) -> Result<WasmPairingHostRuntime, JsValue> {
		console_error_panic_hook::set_once();
		crate::logging::init();
<<<<<<< ours
		require_host_config(&host_config)?;
		let platform = WasmPlatform::from_callbacks(&callbacks)?;
		let spawner = Spawner::default();
		let (stack, stack_refresh) = stack_from_js(&host_config, platform.clone()).await?;
		let host_config = pairing_host_config_from_js(&host_config, stack)?;
		let runtime = HostRuntime::<PairingHost>::with_platforms(
			platform.clone(),
||||||| base
		let bridge = Arc::new(JsBridge::from_js(&callbacks)?);
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			game_platform,
			scanner_platform,
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let host_config = pairing_host_config_from_js(&host_config)?;
		let runtime = PairingHostRuntime::with_platforms(
			platform,
=======
		let bridge = Arc::new(JsBridge::from_js(&callbacks)?);
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			profile_platform,
			game_platform,
			scanner_platform,
			..
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let host_config = pairing_host_config_from_js(&host_config)?;
		let runtime = PairingHostRuntime::with_platforms(
			platform,
>>>>>>> theirs
			host_config,
			spawner.clone(),
			platform.chat(),
			platform.contacts(),
		);
<<<<<<< ours
		platform.install_on(&runtime, &callbacks)?;
		// Last, so a host is told of a stack only once the runtime exists.
		if let Some(refresh) = &stack_refresh {
			start_refresh(refresh, &callbacks, &spawner)?;
||||||| base
		if let Some(status_host) = status_host {
			runtime.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			runtime.set_pocket_platform(pocket_platform);
		}
		if let Some(game_platform) = game_platform {
			runtime.set_game_platform(game_platform);
=======
		if let Some(status_host) = status_host {
			runtime.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			runtime.set_pocket_platform(pocket_platform);
		}

		if let Some(profile_platform) = profile_platform {
			runtime.set_profile_platform(profile_platform);
		}
		if let Some(game_platform) = game_platform {
			runtime.set_game_platform(game_platform);
>>>>>>> theirs
		}
		Ok(Self { runtime, stack_refresh })
	}

	/// The stack the runtime runs: `{ descriptor, generation, stale, expired,
	/// restartRequired, lastRefresh? }`, the value the `stackChanged`
	/// callback receives. `undefined` for a test stack.
	#[wasm_bindgen(js_name = stackStatus)]
	pub fn stack_status(&self) -> JsValue {
		stack_status_to_js(self.stack_refresh.as_ref())
	}

	/// Fetch the stack's descriptor now instead of when the copy is an hour
	/// old. Returns at once. A status the fetch changes arrives through
	/// `stackChanged`, and `stackStatus()` reads it at any time. Does nothing
	/// for a test stack or without a `fetchStackDescriptor` callback.
	#[wasm_bindgen(js_name = refreshStack)]
	pub fn refresh_stack(&self) {
		if let Some(refresh) = &self.stack_refresh {
			refresh.refresh_now();
		}
	}

	/// Build one product-scoped runtime from this pairing host runtime.
	/// Optional platform callbacks are execution-local; shared authority stays here.
	#[wasm_bindgen(js_name = productRuntime)]
	pub fn product_runtime(
		&self,
		product: JsValue,
		core_callbacks: JsValue,
		platform_callbacks: Option<JsValue>,
	) -> Result<WasmProductRuntime, JsValue> {
		let product = product_context_from_js(&product)?;
		let channel = CoreChannel::from_js(&core_callbacks)?;
		let debug_emit = get_optional_function(&core_callbacks, "debugEmit")?;
		let channel_id = product.product_id.to_string();
		let sink = Arc::new(WasmFrameSink { emit_frame: SendWrapper::new(channel.emit_frame) });
		let runtime = match connection_adapters_from_js(platform_callbacks.as_ref())? {
			Some(adapters) => self.runtime.product_runtime_with(product, adapters, sink),
			None => self.runtime.product_runtime(product, sink),
		};
		if let Some(debug_emit) = debug_emit {
			runtime.set_debug_sink(
				ChannelId(channel_id),
				Arc::new(WasmDebugSink { emit: SendWrapper::new(debug_emit) }),
			);
		}
		Ok(WasmProductRuntime::from_parts(runtime, channel.dispose))
	}

	/// Disconnect the shared account-authority session.
	#[wasm_bindgen(js_name = disconnectSession)]
	pub async fn disconnect_session(&self) {
		self.runtime.disconnect_session().await;
	}

	/// Cancel an in-flight pairing flow.
	#[wasm_bindgen(js_name = cancelPairing)]
	pub fn cancel_pairing(&self) {
		self.runtime.cancel_pairing();
	}

	/// Read the active session's X25519 chat identity private key, or
	/// `undefined` when no session is active.
	#[wasm_bindgen(js_name = sessionChatIdentityKey)]
	pub fn session_chat_identity_key(&self) -> Option<Vec<u8>> {
		self.runtime.session_chat_identity_key().map(|key| key.to_vec())
	}

	/// Read the active session's sr25519 statement-store secret, or
	/// `undefined` when no session is active.
	#[wasm_bindgen(js_name = deviceStatementKey)]
	pub fn device_statement_key(&self) -> Option<Vec<u8>> {
		self.runtime.device_statement_key().map(|key| key.to_vec())
	}

	/// Read this device's X25519 encryption secret, the one behind
	/// `deviceEncPublicKey`, or `undefined` before pairing.
	#[wasm_bindgen(js_name = deviceEncryptionKey)]
	pub async fn device_encryption_key(&self) -> Result<Option<Vec<u8>>, JsValue> {
		Ok(self.runtime.device_encryption_key().await?.map(|key| key.to_vec()))
	}

	/// Resolve a product's hard-subtree public key from the cache, the
	/// persisted slot, or the Account Holder. `timeoutMs` bounds that wait and
	/// exceeding it rejects. `undefined` when no session is active.
	#[wasm_bindgen(js_name = productSubtreePublicKey)]
	pub async fn product_subtree_public_key(
		&self,
		raw_product_id: String,
		timeout_ms: Option<u32>,
	) -> Result<Option<Vec<u8>>, JsValue> {
		Ok(self
			.runtime
			.product_subtree_public_key(&product_id_from_js(&raw_product_id)?, timeout_ms)
			.await?
			.map(|key| key.to_vec()))
	}

	/// Activate an externally persisted canonical session without writing it
	/// to core storage; resolves only after product frames may use it.
	#[wasm_bindgen(js_name = activateExternalSession)]
	pub async fn activate_external_session(&self, blob: Vec<u8>) -> Result<(), JsValue> {
		self.runtime.activate_external_session(&blob).await?;
		Ok(())
	}

	/// Restore the persisted auth session and resolve only after it is active.
	#[wasm_bindgen(js_name = activateStoredSession)]
	pub async fn activate_stored_session(&self) -> Result<(), JsValue> {
		self.runtime.activate_stored_session().await?;
		Ok(())
	}

	/// Notify the runtime that the auth session slot may have changed.
	#[wasm_bindgen(js_name = notifySessionStoreChanged)]
	pub fn notify_session_store_changed(&self) {
		self.runtime.notify_session_store_changed();
	}

	/// Notify the runtime that the host's contacts changed, so cached contact
	/// handles are dropped and the next resolution reads the list.
	#[wasm_bindgen(js_name = notifyContactsChanged)]
	pub fn notify_contacts_changed(&self) {
		self.runtime.notify_contacts_changed();
	}

	/// Pairing hosts cannot expose the signing host's private Chat roster.
	#[wasm_bindgen(js_name = getNativeChatContacts)]
	pub async fn get_native_chat_contacts(&self) -> Result<JsValue, JsValue> {
		Err(JsValue::from_str("native Chat contacts are unsupported on a pairing host"))
	}

	/// Read a permission authorization status for a product.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[wasm_bindgen(js_name = permissionAuthorizationStatus)]
	pub async fn permission_authorization_status(
		&self,
		raw_product_id: String,
		payload: Vec<u8>,
	) -> Result<JsValue, JsValue> {
		permission_authorization_status(&self.runtime, &raw_product_id, &payload).await
	}

	/// Read permission authorization statuses for a product.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[wasm_bindgen(js_name = permissionAuthorizationStatuses)]
	pub async fn permission_authorization_statuses(
		&self,
		raw_product_id: String,
		payloads: Array,
	) -> Result<Array, JsValue> {
		permission_authorization_statuses(&self.runtime, &raw_product_id, &payloads).await
	}

	/// Update a stored permission authorization status for a product.
	#[wasm_bindgen(js_name = setPermissionAuthorizationStatus)]
	pub async fn set_permission_authorization_status(
		&self,
		raw_product_id: String,
		payload: Vec<u8>,
		status: String,
	) -> Result<(), JsValue> {
		set_permission_authorization_status(&self.runtime, &raw_product_id, &payload, &status).await
	}

	/// Clear one product's durable and in-memory capability state and the
	/// values it wrote to product storage.
	#[wasm_bindgen(js_name = clearProductState)]
	pub async fn clear_product_state(&self, raw_product_id: String) -> Result<(), JsValue> {
		self.runtime.clear_product_state(&product_id_from_js(&raw_product_id)?).await?;
		Ok(())
	}

	/// Clear canonical paired-session state without notifying the peer.
	#[wasm_bindgen(js_name = resetSessionState)]
	pub async fn reset_session_state(&self) {
		self.runtime.reset_session_state().await;
	}

	/// Take one reference on the product's worker for a modality holder. The
	/// first one reports `"Start"` to the host's `requestWorkerTransition`
	/// callback. Pair every call with one `releaseWorker`. An id that is not a
	/// product id is logged and dropped.
	#[wasm_bindgen(js_name = acquireWorker)]
	pub fn acquire_worker(&self, raw_product_id: String) {
		acquire_worker(&self.runtime, &raw_product_id);
	}

	/// Report that the product's worker stopped running without being asked
	/// to. While references remain, `"Start"` is reported again to the
	/// host's `requestWorkerTransition` callback. An id that is not a product
	/// id is logged and dropped.
	#[wasm_bindgen(js_name = workerExited)]
	pub fn worker_exited(&self, product_id: String) {
		worker_exited(&self.runtime, &product_id);
	}

	/// Release one reference. The last one reports `"Stop"`, after which the
	/// host may stop the worker; releasing with none held is a no-op, and so
	/// is an id that is not a product id.
	#[wasm_bindgen(js_name = releaseWorker)]
	pub fn release_worker(&self, raw_product_id: String) {
		release_worker(&self.runtime, &raw_product_id);
	}
}

/// Whether `productId` is a first-party product the host grants every
/// `RemotePermission` without prompting.
///
/// Trusted products bypass recorded permissions and permission prompts. Device
/// permissions still need the OS grant. Hosts mediating product network access
/// can use this check before storage.
///
/// Normalizes before matching, and answers `false` for an id that does not
/// normalize, so an unknown spelling is never read as trusted.
#[wasm_bindgen(js_name = hasTrustedRemotePermissions)]
pub fn has_trusted_remote_permissions_for_wasm(raw_product_id: String) -> bool {
	crate::platform::ProductId::normalizes_to_trusted_remote_permissions(&raw_product_id)
}

/// Strictly decode a SCALE-encoded core-storage key for host storage policy.
#[wasm_bindgen(js_name = describeCoreStorageKey)]
pub fn describe_core_storage_key_for_wasm(encoded: Vec<u8>) -> Result<JsValue, JsValue> {
	let description = crate::platform::describe_core_storage_key(&encoded)
		.map_err(|error| JsValue::from_str(&error.to_string()))?;
	core_storage_description_to_js(description)
}

fn core_storage_description_to_js(
	description: crate::platform::CoreStorageKeyDescription,
) -> Result<JsValue, JsValue> {
	let value = js_sys::Object::new();
	Reflect::set(&value, &JsValue::from_str("kind"), &JsValue::from_str(description.kind))?;
	if let Some(owner) = description.owner {
		let (name, owner) = match owner {
			crate::platform::CoreStorageKeyOwner::Product(product_id) => {
				("productId", product_id.to_string())
			},
			crate::platform::CoreStorageKeyOwner::ProductLabel(label) => ("productLabel", label),
		};
		Reflect::set(&value, &JsValue::from_str(name), &JsValue::from_str(&owner))?;
	}
	Ok(value.into())
}

/// Read strict historical ownership metadata for cleanup, never permission authority.
#[wasm_bindgen(js_name = describeEpoca026CoreStorageKey)]
pub fn describe_epoca026_core_storage_key_for_wasm(encoded: Vec<u8>) -> Result<JsValue, JsValue> {
	let description = crate::platform::epoca026::describe_epoca026_core_storage_key(&encoded)
		.map_err(|error| JsValue::from_str(&error.to_string()))?;
	let value = js_sys::Object::new();
	Reflect::set(&value, &JsValue::from_str("kind"), &JsValue::from_str(description.kind))?;
	if let Some(product_id) = description.product_id {
		Reflect::set(&value, &JsValue::from_str("productId"), &JsValue::from_str(&product_id))?;
	}
	Ok(value.into())
}

/// Convert only a strictly decoded Epoca 0.26 key; retired permission grants are rejected.
#[wasm_bindgen(js_name = migrateEpoca026CoreStorageKey)]
pub fn migrate_epoca026_core_storage_key_for_wasm(encoded: Vec<u8>) -> Result<JsValue, JsValue> {
	let migrated = crate::platform::epoca026::migrate_epoca026_core_storage_key(&encoded)
		.map_err(|error| JsValue::from_str(&error.to_string()))?;
	let value = js_sys::Object::new();
	Reflect::set(
		&value,
		&JsValue::from_str("key"),
		&Uint8Array::from(migrated.current_encoded_key.as_slice()),
	)?;
	let legacy = js_sys::Object::new();
	Reflect::set(
		&legacy,
		&JsValue::from_str("kind"),
		&JsValue::from_str(migrated.legacy_description.kind),
	)?;
	if let Some(product_id) = migrated.legacy_description.product_id {
		Reflect::set(&legacy, &JsValue::from_str("productId"), &JsValue::from_str(&product_id))?;
	}
	Reflect::set(&value, &JsValue::from_str("legacyDescription"), &legacy)?;
	Reflect::set(
		&value,
		&JsValue::from_str("description"),
		&core_storage_description_to_js(migrated.current_description)?,
	)?;
	Ok(value.into())
}

#[cfg(feature = "wasm-signing-host")]
/// JS-callable handle to a wallet-local signing-host runtime.
#[wasm_bindgen]
pub struct WasmSigningHostRuntime {
	runtime: HostRuntime<SigningHost>,
	/// The refresh of the stack's descriptor, or `None` for a test stack.
	stack_refresh: Option<StackRefresh>,
}

#[cfg(feature = "wasm-signing-host")]
#[wasm_bindgen]
impl WasmSigningHostRuntime {
	/// Answer resource allocation as granted without performing it.
	///
	/// A test host serves suites that exercise allowance-dependent product
	/// paths without an on-chain personhood identity. Nothing is allocated, so
	/// a green run says the product handles a grant, not that a host would
	/// have given one.
	///
	/// Preimage submissions then stay in the core: the Bulletin allowance was
	/// never authorized on chain, so a real `store` would be refused. The
	/// product gets the content key back and reads the value from the core's
	/// lookup cache, as after a landed submission.
	#[cfg(feature = "test-host")]
	#[wasm_bindgen(js_name = setGrantAllowancesUnchecked)]
	pub fn set_grant_allowances_unchecked(&self, granted: bool) {
		self.runtime.set_grant_allowances_unchecked(granted);
	}

	/// All durable registrations as SCALE `Vec<ReceivingRegistration>`.
	#[wasm_bindgen(js_name = receivingPending)]
	pub async fn receiving_pending(&self) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.pending()
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Acknowledge the exact durable local revision synchronized by transport.
	#[wasm_bindgen(js_name = receivingSynchronized)]
	pub async fn receiving_synchronized(
		&self,
		product_id: String,
		revision: u64,
	) -> Result<bool, JsValue> {
		self.runtime
			.receiving()
			.synchronized(&product_id, revision)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Verify source chain/channel/topics and all candidates; returns SCALE `Vec<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingIngest)]
	pub async fn receiving_ingest(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		actual_channel: String,
		actual_topics: Vec<String>,
		frame: Vec<u8>,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.ingest(
				&product_id,
				revision,
				watch_id,
				actual_genesis,
				actual_channel,
				actual_topics,
				frame,
			)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Authenticate a raw SCALE statement; returns SCALE `Vec<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingIngestStatement)]
	pub async fn receiving_ingest_statement(
		&self,
		product_id: String,
		revision: u64,
		watch_id: String,
		actual_genesis: String,
		statement: Vec<u8>,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.ingest_statement(&product_id, revision, watch_id, actual_genesis, statement)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Reserve display after grace and revalidation; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingPrepareDisplay)]
	pub async fn receiving_prepare_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.prepare_display(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Validate a click without enqueueing activation; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingValidateActivation)]
	pub async fn receiving_validate_activation(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.validate_activation(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Confirm actual platform display, not ingestion or transport acknowledgement.
	#[wasm_bindgen(js_name = receivingConfirmDisplay)]
	pub async fn receiving_confirm_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.confirm_display(&product_id, revision, event_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Clear a reservation only after explicit platform display failure.
	#[wasm_bindgen(js_name = receivingCancelDisplay)]
	pub async fn receiving_cancel_display(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.cancel_display(&product_id, revision, event_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Resolve a click under current authority; returns SCALE `Option<ReceivingEvent>`.
	#[wasm_bindgen(js_name = receivingActivate)]
	pub async fn receiving_activate(
		&self,
		product_id: String,
		revision: u64,
		event_id: String,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.receiving()
			.activate(&product_id, revision, event_id)
			.await
			.map(|value| value.encode())
			.map_err(receiving_error_to_js)
	}

	/// Revoke locally without waiting for remote transport.
	#[wasm_bindgen(js_name = receivingRevoke)]
	pub async fn receiving_revoke(&self, product_id: String) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.revoke(&product_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// Queue synchronization after durable provider-token rotation.
	#[wasm_bindgen(js_name = receivingMarkTransportChanged)]
	pub async fn receiving_mark_transport_changed(
		&self,
		product_id: String,
	) -> Result<(), JsValue> {
		self.runtime
			.receiving()
			.mark_transport_changed(&product_id)
			.await
			.map_err(receiving_error_to_js)
	}

	/// The product's hard-subtree public key, derived from the active session
	/// root, or `undefined` while no session is active.
	///
	/// Paired with `deriveProductAccountPublicKey` and `productAccountAddress`
	/// this gives a host the product's address without asking the product.
	#[wasm_bindgen(js_name = productSubtreePublicKey)]
	pub fn product_subtree_public_key(
		&self,
		raw_product_id: String,
	) -> Result<Option<Vec<u8>>, JsValue> {
		self.runtime
			.product_subtree_public_key(&product_id_from_js(&raw_product_id)?)
			.map(|key| key.map(|key| key.to_vec()))
			.map_err(Into::into)
	}

	/// Answer these resource tags as refused, replacing any earlier set.
	///
	/// A suite proving its product survives a refused resource needs that one
	/// withheld while the rest stay granted. The tag is the
	/// `AllocatableResource` variant name, so `SmartContractAllowance`
	/// withholds every derivation index.
	#[cfg(feature = "test-host")]
	#[wasm_bindgen(js_name = setWithheldResources)]
	pub fn set_withheld_resources(&self, tags: Vec<String>) {
		self.runtime.set_withheld_resources(tags);
	}

	/// Keep preimage submissions in the core instead of the Bulletin chain.
	///
	/// For a test host whose wallet answers allowances in-page: the Bulletin
	/// allowance it hands out was never authorized on chain, so a real `store`
	/// would be refused at dry-run. The product gets the content key back and
	/// reads the value from the core's lookup cache, as after a landed
	/// submission. A refused Bulletin allowance still refuses the submission.
	#[cfg(feature = "test-host")]
	#[wasm_bindgen(js_name = setSubmitPreimagesLocally)]
	pub fn set_submit_preimages_locally(&self, local: bool) {
		self.runtime.set_submit_preimages_locally(local);
	}

	/// Build a shared signing runtime from host callbacks and host config.
	/// Resolves once the core has read its stack record from the host's core
	/// storage, or after a few seconds without it.
	pub async fn create(
		callbacks: JsValue,
		host_config: JsValue,
	) -> Result<WasmSigningHostRuntime, JsValue> {
		console_error_panic_hook::set_once();
		crate::logging::init();
<<<<<<< ours
		require_host_config(&host_config)?;
		let platform = WasmPlatform::from_callbacks(&callbacks)?;
		let spawner = Spawner::default();
		let (stack, stack_refresh) = stack_from_js(&host_config, platform.clone()).await?;
		let host_config = signing_host_config_from_js(&host_config, stack)?;
		let runtime = HostRuntime::<SigningHost>::with_platforms(
			platform.clone(),
||||||| base
		let bridge = Arc::new(JsBridge::from_js(&callbacks)?);
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			game_platform,
			scanner_platform,
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let host_config = signing_host_config_from_js(&host_config)?;
		let runtime = SigningHostRuntime::with_platforms(
			platform,
=======
		let bridge = Arc::new(JsBridge::from_js(&callbacks)?);
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			profile_platform,
			identity_backend_host,
			native_wallet,
			game_platform,
			scanner_platform,
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let host_config = signing_host_config_from_js(&host_config)?;
		let runtime = SigningHostRuntime::with_platforms(
			platform,
>>>>>>> theirs
			host_config,
<<<<<<< ours
			spawner.clone(),
			platform.chat(),
			platform.contacts(),
||||||| base
			spawner,
			chat_platform,
			contacts_platform,
=======
			spawner,
			chat_platform,
			contacts_platform,
			native_wallet,
>>>>>>> theirs
		);
<<<<<<< ours
		platform.install_on(&runtime, &callbacks)?;
		// Last, so a host is told of a stack only once the runtime exists.
		if let Some(refresh) = &stack_refresh {
			start_refresh(refresh, &callbacks, &spawner)?;
||||||| base
		if let Some(status_host) = status_host {
			runtime.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			runtime.set_pocket_platform(pocket_platform);
		}
		if let Some(game_platform) = game_platform {
			runtime.set_game_platform(game_platform);
=======
		if let Some(identity_backend_host) = identity_backend_host {
			runtime.set_identity_backend_host(identity_backend_host);
		}
		if let Some(profile_platform) = profile_platform {
			runtime.set_profile_platform(profile_platform);
		}
		if let Some(status_host) = status_host {
			runtime.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			runtime.set_pocket_platform(pocket_platform);
		}

		if let Some(game_platform) = game_platform {
			runtime.set_game_platform(game_platform);
>>>>>>> theirs
		}
		Ok(Self { runtime, stack_refresh })
	}

	/// The stack the runtime runs: `{ descriptor, generation, stale, expired,
	/// restartRequired, lastRefresh? }`, the value the `stackChanged`
	/// callback receives. `undefined` for a test stack.
	#[wasm_bindgen(js_name = stackStatus)]
	pub fn stack_status(&self) -> JsValue {
		stack_status_to_js(self.stack_refresh.as_ref())
	}

	/// Fetch the stack's descriptor now instead of when the copy is an hour
	/// old. Returns at once. A status the fetch changes arrives through
	/// `stackChanged`, and `stackStatus()` reads it at any time. Does nothing
	/// for a test stack or without a `fetchStackDescriptor` callback.
	#[wasm_bindgen(js_name = refreshStack)]
	pub fn refresh_stack(&self) {
		if let Some(refresh) = &self.stack_refresh {
			refresh.refresh_now();
		}
	}

	/// Build one product-scoped runtime from this signing host.
	/// Optional platform callbacks are execution-local; shared authority stays here.
	#[wasm_bindgen(js_name = productRuntime)]
	pub fn product_runtime(
		&self,
		product: JsValue,
		core_callbacks: JsValue,
		platform_callbacks: Option<JsValue>,
	) -> Result<WasmProductRuntime, JsValue> {
		let product = product_context_from_js(&product)?;
		let channel = CoreChannel::from_js(&core_callbacks)?;
		let sink = Arc::new(WasmFrameSink { emit_frame: SendWrapper::new(channel.emit_frame) });
		let runtime = match connection_adapters_from_js(platform_callbacks.as_ref())? {
			Some(adapters) => self.runtime.product_runtime_with(product, adapters, sink),
			None => self.runtime.product_runtime(product, sink),
		};
		Ok(WasmProductRuntime::from_parts(runtime, channel.dispose))
	}

	/// Disconnect the active wallet-local session.
	#[wasm_bindgen(js_name = disconnectSession)]
	pub async fn disconnect_session(&self) {
		self.runtime.disconnect_session().await;
	}

	/// Import an existing iOS-compatible Lite Person key into RFC-0024 state.
	#[wasm_bindgen(js_name = ensureLegacyLitePersonProvider)]
	pub async fn ensure_legacy_lite_person_provider(
		&self,
		people_chain_id: Vec<u8>,
		owner: String,
	) -> Result<(), JsValue> {
		let people_chain_id: [u8; 32] = people_chain_id
			.try_into()
			.map_err(|_| JsValue::from_str("People chain id must be exactly 32 bytes"))?;
		self.runtime
			.ensure_legacy_lite_person_provider(people_chain_id, &product_id_from_js(&owner)?)
			.await
			.map_err(JsValue::from)
	}

	/// Pre-warm PGAS through the canonical SmartContractAllowance claim.
	#[wasm_bindgen(js_name = prewarmSmartContractAllowance)]
	pub async fn prewarm_smart_contract_allowance(
		&self,
		product_id: String,
		derivation_index: Vec<u8>,
	) -> Result<(), JsValue> {
		let derivation_index = decode_bytes(derivation_index, "invalid SCALE DerivationIndex")
			.map_err(GenericError::from)?;
		self.runtime
			.prewarm_smart_contract_allowance(&product_id_from_js(&product_id)?, derivation_index)
			.await
			.map_err(JsValue::from)
	}

	/// Tell the runtime that the host's contact list changed, so cached
	/// handles are dropped and the next resolution reads the list.
	#[wasm_bindgen(js_name = notifyContactsChanged)]
	pub fn notify_contacts_changed(&self) {
		self.runtime.notify_contacts_changed();
	}

	/// Read the active local session's X25519 chat identity private key.
	#[wasm_bindgen(js_name = sessionChatIdentityKey)]
	pub fn session_chat_identity_key(&self) -> Option<Vec<u8>> {
		self.runtime.session_chat_identity_key().map(|key| key.to_vec())
	}

	/// Read this browser's X25519 encryption secret, generating and persisting
	/// it on first read.
	#[wasm_bindgen(js_name = deviceEncryptionKey)]
	pub async fn device_encryption_key(&self) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.device_encryption_key()
			.await
			.map(|key| key.to_vec())
			.map_err(JsValue::from)
	}

	/// Activate a wallet-local session from raw BIP-39 entropy.
	#[wasm_bindgen(js_name = activateLocalSession)]
	pub async fn activate_local_session(&self, secret: Vec<u8>) -> Result<(), JsValue> {
		self.runtime.activate_local_session(RootEntropy::new(secret)).await?;
		Ok(())
	}

	/// Activate a wallet-local session and attach known identity metadata.
	#[wasm_bindgen(js_name = activateLocalSessionWithIdentity)]
	pub async fn activate_local_session_with_identity(
		&self,
		secret: Vec<u8>,
		lite_username: Option<String>,
	) -> Result<(), JsValue> {
		self.runtime
			.activate_local_session_with_identity(RootEntropy::new(secret), lite_username)
			.await?;
		Ok(())
	}

	/// Capture an opaque activation fence and its UID account.
	#[wasm_bindgen(js_name = localIdentityContext)]
	pub fn local_identity_context(&self) -> Result<JsValue, JsValue> {
		let context = self.runtime.local_identity_context().map_err(JsValue::from)?;
		let json = serde_json::to_string(&context)
			.map_err(|error| JsValue::from_str(&error.to_string()))?;
		js_sys::JSON::parse(&json)
	}

	/// Return the UID public key followed by its native sr25519 backend-auth proof.
	#[wasm_bindgen(js_name = localIdentityAuthProof)]
	pub fn local_identity_auth_proof(
		&self,
		activation_id: String,
		challenge: Vec<u8>,
	) -> Result<Vec<u8>, JsValue> {
		self.runtime
			.local_identity_auth_proof(&activation_id, &challenge)
			.map_err(JsValue::from)
	}

	/// Build registration JSON without exporting entropy or implementing proofs in JavaScript.
	#[wasm_bindgen(js_name = localLiteRegistrationBody)]
	pub async fn local_lite_registration_body(
		&self,
		activation_id: String,
		username_base: String,
		verifier: Vec<u8>,
	) -> Result<String, JsValue> {
		let verifier = verifier
			.as_slice()
			.try_into()
			.map_err(|_| JsValue::from_str("attester must be 32 bytes"))?;
		self.runtime
			.local_lite_registration_body(&activation_id, &username_base, verifier)
			.await
			.map_err(JsValue::from)
	}

	/// Install freshly verified dotNS metadata only for the captured local activation.
	#[wasm_bindgen(js_name = refreshLocalIdentity)]
	pub async fn refresh_local_identity(&self, activation_id: String) -> Result<JsValue, JsValue> {
		let identity = self
			.runtime
			.refresh_local_identity_for(&activation_id)
			.await
			.map_err(JsValue::from)?;
		let json = serde_json::to_string(&identity)
			.map_err(|error| JsValue::from_str(&error.to_string()))?;
		js_sys::JSON::parse(&json)
	}

<<<<<<< ours
	/// Revoke one product's grants from the current local activation and
	/// clear the values it wrote to product storage.
||||||| base
	/// Revoke one product's grants from the current local activation.
=======
	/// Read finalized allowance state for this activation; never allocate or sign.
	#[wasm_bindgen(js_name = getWalletAllowanceSnapshot)]
	pub async fn get_wallet_allowance_snapshot(
		&self,
		activation_id: String,
		product_ids: Vec<String>,
	) -> Result<JsValue, JsValue> {
		let snapshot = self
			.runtime
			.get_wallet_allowance_snapshot(&activation_id, product_ids)
			.await
			.map_err(JsValue::from)?;
		let json = serde_json::to_string(&snapshot)
			.map_err(|error| JsValue::from_str(&error.to_string()))?;
		js_sys::JSON::parse(&json)
	}

	/// Read the active signing wallet's trusted native Chat directory for host UI.
	#[wasm_bindgen(js_name = getNativeChatContacts)]
	pub async fn get_native_chat_contacts(&self) -> Result<JsValue, JsValue> {
		let snapshot = self.runtime.get_native_chat_contacts().await.map_err(JsValue::from)?;
		let json = serde_json::to_string(&snapshot)
			.map_err(|error| JsValue::from_str(&error.to_string()))?;
		js_sys::JSON::parse(&json)
	}
	/// Revoke one product's grants from the current local activation.
>>>>>>> theirs
	#[wasm_bindgen(js_name = clearProductState)]
	pub async fn clear_product_state(&self, raw_product_id: String) -> Result<(), JsValue> {
		self.runtime.clear_product_state(&product_id_from_js(&raw_product_id)?).await?;
		Ok(())
	}

	/// Read a permission authorization status for a product.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[wasm_bindgen(js_name = permissionAuthorizationStatus)]
	pub async fn permission_authorization_status(
		&self,
		raw_product_id: String,
		payload: Vec<u8>,
	) -> Result<JsValue, JsValue> {
		permission_authorization_status(&self.runtime, &raw_product_id, &payload).await
	}

	/// Read permission authorization statuses for a product.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	#[wasm_bindgen(js_name = permissionAuthorizationStatuses)]
	pub async fn permission_authorization_statuses(
		&self,
		raw_product_id: String,
		payloads: Array,
	) -> Result<Array, JsValue> {
		permission_authorization_statuses(&self.runtime, &raw_product_id, &payloads).await
	}

	/// Update a stored permission authorization status for a product.
	#[wasm_bindgen(js_name = setPermissionAuthorizationStatus)]
	pub async fn set_permission_authorization_status(
		&self,
		raw_product_id: String,
		payload: Vec<u8>,
		status: String,
	) -> Result<(), JsValue> {
		set_permission_authorization_status(&self.runtime, &raw_product_id, &payload, &status).await
	}

	/// Take one reference on the product's worker for a modality holder. The
	/// first one reports `"Start"` to the host's `requestWorkerTransition`
	/// callback. Pair every call with one `releaseWorker`. An id that is not a
	/// product id is logged and dropped.
	#[wasm_bindgen(js_name = acquireWorker)]
	pub fn acquire_worker(&self, raw_product_id: String) {
		acquire_worker(&self.runtime, &raw_product_id);
	}

	/// Report that the product's worker stopped running without being asked
	/// to. While references remain, `"Start"` is reported again to the
	/// host's `requestWorkerTransition` callback. An id that is not a product
	/// id is logged and dropped.
	#[wasm_bindgen(js_name = workerExited)]
	pub fn worker_exited(&self, product_id: String) {
		worker_exited(&self.runtime, &product_id);
	}

	/// Release one reference. The last one reports `"Stop"`, after which the
	/// host may stop the worker; releasing with none held is a no-op, and so
	/// is an id that is not a product id.
	#[wasm_bindgen(js_name = releaseWorker)]
	pub fn release_worker(&self, raw_product_id: String) {
		release_worker(&self.runtime, &raw_product_id);
	}
}

/// Derive a product's hard-subtree public key from a session's root entropy.
///
/// Pure: no runtime and no session, so a test harness can work out the address
/// a product will be given before it starts a host. The entropy is the same 32
/// bytes `activateLocalSession` takes.
#[wasm_bindgen(js_name = deriveProductSubtreePublicKey)]
pub fn derive_product_subtree_public_key(
	root_entropy: Vec<u8>,
	raw_product_id: String,
) -> Result<Vec<u8>, JsValue> {
	let product_id = raw_product_id
		.parse::<crate::platform::ProductId>()
		.map_err(|err| JsValue::from_str(&err.to_string()))?;
	RootEntropy::new(root_entropy)
		.derive_product_subtree_keypair(&product_id)
		.map(|keypair| keypair.public.to_bytes().to_vec())
		.map_err(|err| JsValue::from_str(&err.to_string()))
}

/// Soft-derive a product account public key from a product's hard-subtree key
/// and a SCALE-encoded `DerivationIndex`.
///
/// The index crosses encoded rather than as a number so the chain code stays
/// core-owned: a host that rebuilds it wrongly gets a valid-looking wrong
/// address rather than an error.
#[wasm_bindgen(js_name = deriveProductAccountPublicKey)]
pub fn derive_product_account_public_key(
	product_subtree_public_key: Vec<u8>,
	derivation_index: Vec<u8>,
) -> Result<Vec<u8>, JsValue> {
	let subtree = <[u8; 32]>::try_from(product_subtree_public_key.as_slice())
		.map_err(|_| JsValue::from_str("product subtree public key must be 32 bytes"))?;
	let index = v01::DerivationIndex::decode(&mut derivation_index.as_slice())
		.map_err(|err| JsValue::from_str(&format!("derivation index did not decode: {err}")))?;
	crate::host_logic::product_account::derive_product_public_key(
		subtree,
		crate::host_logic::product_account::derivation_index_bytes(&index),
	)
	.map(|public_key| public_key.to_vec())
	.map_err(|err| JsValue::from_str(&err.to_string()))
}

/// Format a product account public key as the SS58 address host-spec C.6
/// mandates, so hosts do not each pick a prefix.
#[wasm_bindgen(js_name = productAccountAddress)]
pub fn product_account_address(public_key: Vec<u8>) -> Result<String, JsValue> {
	let public_key = <[u8; 32]>::try_from(public_key.as_slice())
		.map_err(|_| JsValue::from_str("product account public key must be 32 bytes"))?;
	Ok(crate::host_logic::product_account::product_public_key_to_address(public_key))
}

/// The key the host stores `product_id`'s storage entry `key` under.
///
/// Pure, so a test host can seed an entry where the core will read it without
/// rebuilding the core's namespacing or its product id normalization.
#[wasm_bindgen(js_name = productStorageKey)]
pub fn product_storage_key(product_id: String, key: String) -> Result<String, JsValue> {
	let product_id = product_id
		.parse::<ProductId>()
		.map_err(|err| JsValue::from_str(&err.to_string()))?;
	Ok(crate::platform::ProductStorageKey::new(product_id, key).encode())
}

/// The ring-VRF member for `entropy`, derived through the module this core
/// loads on demand.
///
/// For test hosts: it shows the core finds `truapi_verifiable` beside it and accepts
/// the build it pins, which no product call reaches without a chain.
#[cfg(feature = "test-host")]
#[wasm_bindgen(js_name = ringVrfMember)]
pub async fn ring_vrf_member(entropy: Vec<u8>) -> Result<Vec<u8>, JsValue> {
	let entropy = <[u8; 32]>::try_from(entropy.as_slice())
		.map_err(|_| JsValue::from_str("ring-VRF entropy must be 32 bytes"))?;
	crate::runtime::ring_vrf_member(&entropy)
		.await
		.map(|member| member.to_vec())
		.map_err(|err| JsValue::from_str(&err.to_string()))
}

/// Set the live log level (`off`/`error`/`warn`/`info`/`debug`/`trace`).
/// Hosts may call this during boot, or again at any time to re-tune verbosity.
/// Unknown values are parsed as `off`.
#[wasm_bindgen(js_name = setLogLevel)]
pub fn set_log_level(level: &str) {
	crate::logging::set_level_from_str(level);
}

/// JS-callable handle to one product-scoped TrUAPI core.
#[wasm_bindgen]
pub struct WasmProductRuntime {
	inner: Rc<WasmCoreInner>,
}

impl WasmProductRuntime {
	fn from_parts(core: ProductRuntime, dispose_fn: Function) -> Self {
		Self {
			inner: Rc::new(WasmCoreInner {
				core,
				dispose_fn: SendWrapper::new(dispose_fn),
				disposed: Cell::new(false),
				disposing: Cell::new(false),
			}),
		}
	}
}

#[wasm_bindgen]
impl WasmProductRuntime {
	/// Build the core from a JS callbacks object. The object must define
	/// every host capability the [`crate::platform::Platform`] trait set
	/// requires (camelCase property names; see the source for the full
	/// list). Resolves once the core has read its stack record from the host's
	/// core storage, or after a few seconds without it. A product runtime
	/// built on its own starts from that record but does not refresh the
	/// descriptor: it has no `stackStatus` or `refreshStack`, and a host
	/// runtime is what keeps the stack current.
	pub async fn create(
		callbacks: JsValue,
		runtime_config: JsValue,
	) -> Result<WasmProductRuntime, JsValue> {
		// Surface Rust panics to the browser console. A panic mid-dispatch
		// aborts the call as a wasm trap; the host should treat a thrown error
		// from `receiveFrame` as a fatal-instance signal and rebuild the
		// core rather than continue using it.
		console_error_panic_hook::set_once();
		crate::logging::init();
		require_host_config(&runtime_config)?;
		let platform = WasmPlatform::from_callbacks(&callbacks)?;
		let channel = CoreChannel::from_js(&callbacks)?;
		let frame_sink =
			Arc::new(WasmFrameSink { emit_frame: SendWrapper::new(channel.emit_frame) });
<<<<<<< ours
		let spawner = Spawner::default();
		let (stack, _no_refresh) = stack_from_js(&runtime_config, platform.clone()).await?;
		let (host_config, product) = runtime_config_from_js(&runtime_config, stack)?;
		let pairing = HostRuntime::<PairingHost>::with_platforms(
			platform.clone(),
			host_config,
			spawner,
			platform.chat(),
			platform.contacts(),
		);
		platform.install_on(&pairing, &callbacks)?;
||||||| base
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			game_platform,
			scanner_platform,
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let (host_config, product) = runtime_config_from_js(&runtime_config)?;
		// The optional adapters install on the host runtime the product hangs
		// off, not on the product runtime itself.
		let pairing =
			PairingHostRuntime::with_chat_platform(platform, host_config, spawner, chat_platform);
		if let Some(status_host) = status_host {
			pairing.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			pairing.set_pocket_platform(pocket_platform);
		}
		if let Some(game_platform) = game_platform {
			pairing.set_game_platform(game_platform);
		}
		if let Some(scanner_platform) = scanner_platform {
			pairing.set_scanner_platform(scanner_platform);
		}
		if let Some(contacts_platform) = contacts_platform {
			pairing.set_contacts_platform(contacts_platform);
		}
		install_worker_controller(pairing.worker_ledger(), &callbacks)?;
=======
		let WasmPlatformAdapters {
			platform,
			chat_platform,
			contacts_platform,
			status_host,
			pocket_platform,
			profile_platform,
			game_platform,
			scanner_platform,
			..
		} = wasm_platform(bridge);
		let spawner: Spawner = Arc::new(|fut| {
			wasm_bindgen_futures::spawn_local(fut);
		});
		let (host_config, product) = runtime_config_from_js(&runtime_config)?;
		// The optional adapters install on the host runtime the product hangs
		// off, not on the product runtime itself.
		let pairing =
			PairingHostRuntime::with_chat_platform(platform, host_config, spawner, chat_platform);
		if let Some(status_host) = status_host {
			pairing.set_permission_status_host(status_host);
		}
		if let Some(pocket_platform) = pocket_platform {
			pairing.set_pocket_platform(pocket_platform);
		}

		if let Some(profile_platform) = profile_platform {
			pairing.set_profile_platform(profile_platform);
		}
		if let Some(game_platform) = game_platform {
			pairing.set_game_platform(game_platform);
		}
		if let Some(scanner_platform) = scanner_platform {
			pairing.set_scanner_platform(scanner_platform);
		}
		if let Some(contacts_platform) = contacts_platform {
			pairing.set_contacts_platform(contacts_platform);
		}
		install_worker_controller(pairing.worker_ledger(), &callbacks)?;
>>>>>>> theirs
		let core = pairing.product_runtime(product, frame_sink);
		Ok(Self::from_parts(core, channel.dispose))
	}

	/// Notify the runtime that the host's contacts changed, so cached contact
	/// handles are dropped and the next resolution asks the host.
	#[wasm_bindgen(js_name = notifyContactsChanged)]
	pub fn notify_contacts_changed(&self) {
		self.inner.core.notify_contacts_changed();
	}

	/// Push a SCALE-encoded protocol frame into the dispatcher. Responses
	/// (and subscription items) flow back through the `emitFrame`
	/// callback.
	#[wasm_bindgen(js_name = receiveFrame)]
	pub async fn receive_frame(&self, frame: Vec<u8>) -> Result<(), JsValue> {
		self.inner
			.core
			.receive_frame(frame)
			.await
			.map_err(|err| JsValue::from_str(&err.to_string()))
	}

	/// Read a permission authorization status without prompting.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	///
	/// `payload` is a SCALE-encoded `PermissionAuthorizationRequest`.
	#[wasm_bindgen(js_name = permissionAuthorizationStatus)]
	pub async fn permission_authorization_status(
		&self,
		payload: Vec<u8>,
	) -> Result<JsValue, JsValue> {
		let request = decode_permission_authorization_request(&payload)?;
		let status = self.inner.core.permission_authorization_status(request).await?;
		Ok(permission_authorization_status_to_js(status))
	}

	/// Read permission authorization statuses without prompting.
	///
	/// A device capability resolves the host application's OS gate as well as
	/// storage, so an OS refusal reads as `Denied` whatever is stored. Remote,
	/// identity-disclosure and account-access decisions have no OS gate.
	///
	/// `payloads` is an array of SCALE-encoded
	/// `PermissionAuthorizationRequest` values. Results follow the same order.
	#[wasm_bindgen(js_name = permissionAuthorizationStatuses)]
	pub async fn permission_authorization_statuses(
		&self,
		payloads: Array,
	) -> Result<Array, JsValue> {
		let requests = decode_permission_authorization_requests(&payloads)?;
		let statuses = self.inner.core.permission_authorization_statuses(requests).await?;
		let values = Array::new();
		for status in statuses {
			values.push(&permission_authorization_status_to_js(status));
		}
		Ok(values)
	}

	/// Update a stored permission authorization status. Passing
	/// `"NotDetermined"` clears the stored value so the next product request
	/// prompts again.
	#[wasm_bindgen(js_name = setPermissionAuthorizationStatus)]
	pub async fn set_permission_authorization_status(
		&self,
		payload: Vec<u8>,
		status: String,
	) -> Result<(), JsValue> {
		let request = decode_permission_authorization_request(&payload)?;
		let status = permission_authorization_status_from_js(&status)?;
		self.inner.core.set_permission_authorization_status(request, status).await?;
		Ok(())
	}

	/// Tear down the bridge. Invokes the JS-side `dispose` callback so the
	/// host can drop its end of the wiring.
	pub fn dispose(&self) -> Result<(), JsValue> {
		if self.inner.disposed.get() {
			return Ok(());
		}
		if self.inner.disposing.replace(true) {
			return Ok(());
		}

		self.inner.core.dispose();

		let result = self.inner.dispose_fn.call0(&JsValue::NULL).map(|_| ());

		self.inner.disposed.set(true);
		self.inner.disposing.set(false);
		result
	}

	/// Core-owned logout/disconnect. Best-effort notifies the SSO peer when
	/// the session has channel material, then clears in-memory and persisted
	/// session state.
	#[wasm_bindgen(js_name = disconnectSession)]
	pub async fn disconnect_session(&self) -> Result<(), JsValue> {
		self.inner.core.disconnect_session().await;
		Ok(())
	}

	/// Start the host-initiated render subscription for one body. `request` is
	/// a SCALE-encoded `ProductRendererRenderRequest`. `onUpdate` receives each
	/// replacement tree as a SCALE-encoded `RendererNode`. Exactly one terminal
	/// follows: `onComplete` when the stream ended with the last tree standing,
	/// or `onError` when the product could not serve the render and the last
	/// tree is partial. Rejects when this connection may not render.
	#[wasm_bindgen(js_name = render)]
	pub fn render(
		&self,
		request: Vec<u8>,
		on_update: Function,
		on_complete: Function,
		on_error: Function,
	) -> Result<WasmRendererSubscription, JsValue> {
		let request = truapi::latest::ProductRendererRenderRequest::decode(&mut request.as_slice())
			.map_err(|err| JsValue::from_str(&format!("render request did not decode: {err}")))?;
		let mut stream = self
			.inner
			.core
			.control()
			.render(request)
			.map_err(|err| JsValue::from_str(&err.to_string()))?;
		let on_update = SendWrapper::new(on_update);
		let on_complete = SendWrapper::new(on_complete);
		let on_error = SendWrapper::new(on_error);
		let (abort, registration) = AbortHandle::new_pair();
		wasm_bindgen_futures::spawn_local(async move {
			let _ = Abortable::new(
				async move {
					while let Some(item) = stream.next().await {
						match item {
							Ok(node) => {
								let bytes = Uint8Array::from(node.encode().as_slice());
								let _ = on_update.call1(&JsValue::NULL, &bytes);
							},
							Err(error) => {
								let reason = crate::interrupt::interrupt_reason(error);
								let _ = on_error.call1(&JsValue::NULL, &JsValue::from_str(&reason));
								return;
							},
						}
					}
					let _ = on_complete.call0(&JsValue::NULL);
				},
				registration,
			)
			.await;
		});
		Ok(WasmRendererSubscription { abort: Some(abort) })
	}

	/// Publish one host-authored Chat action into this connection's action
	/// stream, buffered until the product subscribes. Takes a SCALE-encoded
	/// `HostChatActionSubscribeItem`.
	#[wasm_bindgen(js_name = publishChatAction)]
	pub fn publish_chat_action(&self, action: Vec<u8>) -> Result<(), JsValue> {
		let action = v01::HostChatActionSubscribeItem::decode(&mut action.as_slice())
			.map_err(|err| JsValue::from_str(&format!("chat action did not decode: {err}")))?;
		self.inner
			.core
			.control()
			.publish_chat_action(action)
			.map_err(|err| JsValue::from_str(&err.to_string()))
	}

	/// Publish one action triggered inside a product-rendered body, buffered
	/// until the product subscribes. Takes a SCALE-encoded
	/// `HostRendererActionSubscribeItem`.
	#[wasm_bindgen(js_name = publishRendererAction)]
	pub fn publish_renderer_action(&self, item: Vec<u8>) -> Result<(), JsValue> {
		let item = truapi::latest::HostRendererActionSubscribeItem::decode(&mut item.as_slice())
			.map_err(|err| JsValue::from_str(&format!("renderer action did not decode: {err}")))?;
		self.inner
			.core
			.control()
			.publish_renderer_action(item)
			.map_err(|err| JsValue::from_str(&err.to_string()))
	}
}

/// Cancellable observation of one render instance. Dropping the handle on the
/// JS side does not stop the stream; call `cancel`.
#[wasm_bindgen]
pub struct WasmRendererSubscription {
	abort: Option<AbortHandle>,
}

#[wasm_bindgen]
impl WasmRendererSubscription {
	/// Stop delivering renderer updates. Idempotent.
	pub fn cancel(&mut self) {
		if let Some(abort) = self.abort.take() {
			abort.abort();
		}
	}
}

/// Resolve the PGAS asset identifier from supplied Asset Hub metadata.
#[wasm_bindgen(js_name = pgasAssetId)]
pub fn pgas_asset_id(metadata_scale: Vec<u8>) -> Result<u32, JsValue> {
	let metadata =
		crate::runtime::statement_allowance::extension::Metadata::decode(&metadata_scale)
			.map_err(|error| JsValue::from_str(&error.to_string()))?;
	metadata
		.constant_u32("Pgas", "PgasAssetId")
		.map_err(|error| JsValue::from_str(&error.to_string()))
}

/// Build the Asset Hub Assets.Account storage key for PGAS.
#[wasm_bindgen(js_name = pgasAssetAccountKey)]
pub fn pgas_asset_account_key(asset_id: u32, account_id_hex: String) -> Result<String, JsValue> {
	let account = parse_hex32(&account_id_hex).map_err(|error| JsValue::from_str(&error))?;
	Ok(format!(
		"0x{}",
		hex::encode(crate::runtime::statement_allowance::pgas::pgas_balance_key(
			asset_id, &account
		))
	))
}

/// Decode the leading u128 balance from an Assets AssetAccount.
#[wasm_bindgen(js_name = pgasDecodeAssetAccountBalance)]
pub fn pgas_decode_asset_account_balance(value_hex: String) -> Result<String, JsValue> {
	let raw = value_hex.strip_prefix("0x").unwrap_or(&value_hex);
	let value = hex::decode(raw).map_err(|error| JsValue::from_str(&error.to_string()))?;
	crate::runtime::statement_allowance::pgas::decode_asset_account_balance(&value)
		.map(|balance| balance.to_string())
		.map_err(|error| JsValue::from_str(&error.to_string()))
}
