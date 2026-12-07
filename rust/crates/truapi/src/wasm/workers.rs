use std::{rc::Rc, sync::Arc};

use super::*;
use crate::{
	RendererObserver, WorkerAttempt, WorkerCrashObserver, WorkerEngine, WorkerExecution,
	WorkerLaunch, WorkerManager, WorkerState, WorkerTransport,
	runtime::worker_manager::{self, WorkerExecutionOpener},
};

pub struct WorkerCallbacks {
	start: Function,
	crashing: Option<Function>,
}

impl WorkerCallbacks {
	pub fn from_js(callbacks: &JsValue) -> Result<Self, JsValue> {
		Ok(Self {
			start: get_function(callbacks, "startWorker")?,
			crashing: get_optional_function(callbacks, "workerCrashing")?,
		})
	}

	pub fn install<Role: HostRole + Send + Sync + 'static>(self, host: &Arc<HostRuntime<Role>>) {
		let crash_observer = self.crashing.map(|callback| -> Arc<dyn WorkerCrashObserver> {
			Arc::new(WebCrashObserver(SendWrapper::new(callback)))
		});
		let engine = Arc::new(WebWorkerEngine(SendWrapper::new(self.start)));
		worker_manager::install_host_engine(host.workers(), host.clone(), engine, crash_observer);
	}
}

struct WebWorkerEngine(SendWrapper<Function>);

struct WebWorkerLaunch(SendWrapper<Option<(JsValue, Function)>>);

impl WorkerLaunch for WebWorkerLaunch {
	fn stop(&self) {
		if let Some((launch, stop)) = self.0.as_ref() &&
			let Err(error) = stop.call0(launch)
		{
			web_sys::console::error_1(&error);
		}
	}
}

struct WebCrashObserver(SendWrapper<Function>);

impl WorkerCrashObserver for WebCrashObserver {
	fn worker_crashing(&self, product: &ProductId, crashes: u32) {
		if let Err(error) = self.0.call2(&JsValue::NULL, &product.as_str().into(), &crashes.into())
		{
			web_sys::console::error_1(&error);
		}
	}
}

#[wasm_bindgen]
impl WorkerAttempt {
	/// The product whose module the engine should start.
	#[wasm_bindgen(getter, js_name = productId)]
	pub fn product_id(&self) -> String {
		self.product().to_string()
	}

	/// Open the transport on the host that issued this attempt.
	#[wasm_bindgen(js_name = openExecution)]
	pub fn open_execution(&self, callbacks: JsValue) -> Result<WasmProductRuntime, JsValue> {
		worker_manager::opener(self)?.open(self, callbacks)
	}
}

struct WebObserver(SendWrapper<Function>);

impl WebObserver {
	fn notify(&self, name: &str, value: &JsValue) {
		if let Err(error) = self.0.call2(&JsValue::NULL, &name.into(), value) {
			web_sys::console::error_1(&error);
		}
	}
}

impl crate::runtime::worker_manager::WorkerObserver for WebObserver {
	fn changed(&self, state: WorkerState) {
		let (name, value) = match state {
			WorkerState::Idle => ("idle", JsValue::UNDEFINED),
			WorkerState::Pending => ("pending", JsValue::UNDEFINED),
			WorkerState::Running { execution } => {
				("running", WasmWorkerExecution(execution).into())
			},
		};
		self.notify(name, &value);
	}

	fn finished(&self) {
		self.notify("finished", &JsValue::UNDEFINED);
	}
}

/// Follow a product's worker for a JavaScript listener.
///
/// The listener is called with `"idle"`, `"pending"`, or `"running"` and its execution, and
/// last with `"finished"` once the host shuts down.
pub fn observe(
	manager: &WorkerManager,
	product: &str,
	listener: Function,
) -> Result<WasmWorkerObservation, JsValue> {
	let observer = Arc::new(WebObserver(SendWrapper::new(listener)));
	Ok(WasmWorkerObservation(crate::runtime::worker_manager::observe_with(
		manager,
		&product_id_from_js(product)?,
		observer,
	)))
}

impl WorkerEngine for WebWorkerEngine {
	fn start(&self, attempt: Arc<WorkerAttempt>) -> Arc<dyn WorkerLaunch> {
		let launched = self
			.0
			.call1(&JsValue::NULL, &(*attempt).clone().into())
			.and_then(|launch| {
				let stop = get_function(&launch, "stop")?;
				Ok((launch, stop))
			})
			.inspect_err(|error| {
				attempt.failed(&js_to_string(error.clone()));
			});
		Arc::new(WebWorkerLaunch(SendWrapper::new(launched.ok())))
	}
}

impl<Role: HostRole + Send + Sync> WorkerExecutionOpener for HostRuntime<Role> {
	type Callbacks = JsValue;
	type Execution = WasmProductRuntime;
	type Error = JsValue;

	fn open(
		&self,
		attempt: &WorkerAttempt,
		callbacks: JsValue,
	) -> Result<WasmProductRuntime, JsValue> {
		let channel = CoreChannel::from_js(&callbacks)?;
		let debug_emit = get_optional_function(&callbacks, "debugEmit")?;
		self.workers().open_execution(attempt, |execution| {
			let sink = Arc::new(WasmFrameSink { emit_frame: SendWrapper::new(channel.emit_frame) });
			let product = crate::host_core::worker_product_runtime(self, execution, sink);
			if let Some(debug_emit) = debug_emit {
				product.set_debug_sink(
					ChannelId(attempt.product().to_string()),
					Arc::new(WasmDebugSink { emit: SendWrapper::new(debug_emit) }),
				);
			}
			let runtime = WasmProductRuntime::from_parts(
				product,
				channel.dispose,
				CoreOwner::Worker(Arc::downgrade(execution)),
			);
			let transport = Arc::new(WebTransport(SendWrapper::new(runtime.inner.clone())));
			Ok((runtime, transport))
		})
	}
}

// The host wrapper shuts down its manager on drop, releasing any still-claimed transport.
struct WebTransport(SendWrapper<Rc<WasmCoreInner>>);

impl WorkerTransport for WebTransport {
	fn close(&self) {
		let result = self.0.close();
		if let Some(provider_result) = self.0.provider_close_result.borrow_mut().as_mut() {
			*provider_result = result;
		}
	}
}

struct WebRenderObserver {
	update: SendWrapper<Function>,
	complete: SendWrapper<Function>,
	error: SendWrapper<Function>,
}

impl RendererObserver for WebRenderObserver {
	fn on_update(&self, node: RendererNode) {
		let bytes = Uint8Array::from(node.encode().as_slice());
		let _ = self.update.call1(&JsValue::NULL, &bytes);
	}

	fn on_complete(&self) {
		let _ = self.complete.call0(&JsValue::NULL);
	}

	fn on_error(&self, reason: String) {
		let _ = self.error.call1(&JsValue::NULL, &JsValue::from_str(&reason));
	}
}

/// Callable worker execution borrowed from a running observation.
#[wasm_bindgen]
pub struct WasmWorkerExecution(Arc<WorkerExecution>);

impl WasmWorkerExecution {
	fn decode<T: Decode>(&self, mut bytes: &[u8], name: &str) -> Result<T, JsValue> {
		if !self.0.is_current() {
			return Err(worker_call_error(crate::ProductRuntimeError::Closed));
		}
		T::decode(&mut bytes)
			.map_err(|error| JsValue::from_str(&format!("{name} did not decode: {error}")))
	}
}

#[wasm_bindgen]
impl WasmWorkerExecution {
	/// The attempt to which these calls are routed.
	#[wasm_bindgen(getter)]
	pub fn id(&self) -> u64 {
		self.0.id()
	}

	/// Open a render subscription on this worker.
	pub fn render(
		&self,
		request: Vec<u8>,
		update: Function,
		complete: Function,
		error: Function,
	) -> Result<WasmRendererSubscription, JsValue> {
		let request = self.decode(&request, "render request")?;
		let observer = Arc::new(WebRenderObserver {
			update: SendWrapper::new(update),
			complete: SendWrapper::new(complete),
			error: SendWrapper::new(error),
		});
		let task = self.0.render_to(request, observer).map_err(worker_call_error)?;
		Ok(WasmRendererSubscription { task: Some(task) })
	}

	/// Send a Chat action to this worker.
	#[wasm_bindgen(js_name = publishChatAction)]
	pub fn publish_chat_action(&self, action: Vec<u8>) -> Result<(), JsValue> {
		let action = self.decode(&action, "chat action")?;
		self.0.publish_chat_action(action).map_err(worker_call_error)
	}

	/// Send a renderer action to this worker.
	#[wasm_bindgen(js_name = publishRendererAction)]
	pub fn publish_renderer_action(&self, item: Vec<u8>) -> Result<(), JsValue> {
		let item = self.decode(&item, "renderer action")?;
		self.0.publish_renderer_action(item).map_err(worker_call_error)
	}
}
