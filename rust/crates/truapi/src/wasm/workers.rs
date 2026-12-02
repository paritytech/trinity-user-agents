use std::{
	rc::Rc,
	sync::{Arc, Weak},
};

use super::*;
use crate::{
	WorkerAttempt, WorkerCrashObserver, WorkerEngine, WorkerExecution, WorkerManager, WorkerState,
	WorkerTransport,
};

pub struct WorkerCallbacks {
	start: Function,
	stop: Function,
	crashing: Option<Function>,
}

impl WorkerCallbacks {
	pub fn from_js(callbacks: &JsValue) -> Result<Self, JsValue> {
		Ok(Self {
			start: get_function(callbacks, "startWorker")?,
			stop: get_function(callbacks, "stopWorker")?,
			crashing: get_optional_function(callbacks, "workerCrashing")?,
		})
	}

	pub fn install<Role: HostRole + Send + Sync + 'static>(self, host: &Arc<HostRuntime<Role>>) {
		let manager = host.workers();
		if let Some(crashing) = self.crashing {
			let observer = WebCrashObserver(SendWrapper::new(crashing));
			assert!(manager.set_crash_observer(Arc::new(observer)));
		}
		let runtime: Arc<dyn OpenWorkerExecution> = host.clone();
		let engine = WebWorkerEngine {
			start: SendWrapper::new(self.start),
			stop: SendWrapper::new(self.stop),
			host: WasmWorkerHost(Arc::downgrade(&runtime)),
		};
		assert!(
			manager.install_engine(Arc::new(engine)),
			"each host installs its worker engine once"
		);
	}
}

struct WebWorkerEngine {
	start: SendWrapper<Function>,
	stop: SendWrapper<Function>,
	host: WasmWorkerHost,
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

pub trait OpenWorkerExecution: Send + Sync {
	fn open(
		&self,
		attempt: &WorkerAttempt,
		callbacks: JsValue,
	) -> Result<WasmProductRuntime, JsValue>;
}

/// The issuing host passed to a worker engine when a start is requested.
#[derive(Clone)]
#[wasm_bindgen]
pub struct WasmWorkerHost(Weak<dyn OpenWorkerExecution>);

#[wasm_bindgen]
impl WasmWorkerHost {
	/// Open the transport for a current attempt issued by this host.
	#[wasm_bindgen(js_name = openWorkerExecution)]
	pub fn open_worker_execution(
		&self,
		attempt: &WorkerAttempt,
		callbacks: JsValue,
	) -> Result<WasmProductRuntime, JsValue> {
		self.0
			.upgrade()
			.ok_or_else(|| JsValue::from_str("worker host is closed"))?
			.open(attempt, callbacks)
	}
}

struct WebObserver(SendWrapper<Function>);

impl crate::runtime::worker_manager::WorkerObserver for WebObserver {
	fn changed(&self, state: WorkerState) {
		let (name, value) = match state {
			WorkerState::Idle => ("idle", JsValue::UNDEFINED),
			WorkerState::Pending => ("pending", JsValue::UNDEFINED),
			WorkerState::Running(execution) => ("running", WasmWorkerExecution(execution).into()),
		};
		if let Err(error) = self.0.call2(&JsValue::NULL, &name.into(), &value) {
			web_sys::console::error_1(&error);
		}
	}
}

pub fn observe(
	manager: &WorkerManager,
	product: &str,
	listener: Function,
) -> Result<WasmWorkerObservation, JsValue> {
	let observer = WebObserver(SendWrapper::new(listener));
	Ok(WasmWorkerObservation(crate::runtime::worker_manager::observe_with(
		manager,
		&product_id_from_js(product)?,
		observer,
	)))
}

impl WorkerEngine for WebWorkerEngine {
	fn start(&self, product: &ProductId, attempt: Arc<WorkerAttempt>) {
		if let Err(error) = self.start.call3(
			&JsValue::NULL,
			&product.as_str().into(),
			&(*attempt).clone().into(),
			&self.host.clone().into(),
		) {
			attempt.failed(&js_to_string(error));
		}
	}

	fn stop(&self, product: &ProductId, id: u64) {
		if let Err(error) = self.stop.call2(&JsValue::NULL, &product.as_str().into(), &id.into()) {
			web_sys::console::error_1(&error);
		}
	}
}

impl<Role: HostRole + Send + Sync> OpenWorkerExecution for HostRuntime<Role> {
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
				CoreOwner::Worker {
					attempt: attempt.clone(),
					execution: Arc::downgrade(execution),
				},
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
		let _ = self.0.close();
	}
}

/// Callable worker execution borrowed from a running observation.
#[wasm_bindgen]
pub struct WasmWorkerExecution(Arc<WorkerExecution>);

impl WasmWorkerExecution {
	fn decode<T: Decode>(&self, bytes: &[u8], name: &str) -> Result<T, JsValue> {
		if !self.0.is_current() {
			return Err(worker_call_error(crate::ProductRuntimeError::Closed));
		}
		decode_worker_call(bytes, name)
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
		let stream = self.0.render(request).map_err(worker_call_error)?;
		Ok(observe_render(stream, update, complete, error))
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
