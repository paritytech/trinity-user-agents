//! The guest as a wasm module translated to C, behind a safe interface.
//!
//! `sandbox/shim.c` instantiates the translated module, checks every address the guest
//! passes against its memory, and returns a trap as a number. This module is the Rust
//! side of that file.

// The translated guest and its host callbacks are foreign functions.
#![allow(unsafe_code)]

use core::{cell::RefCell, ffi::c_void, ptr::NonNull, slice};
use std::{rc::Rc, sync::Once};

use truapi_worker_guest::{
	GuestHost, GuestLimits, HttpFailure, HttpResponse, LogLevel, StartError, TimeSettings,
};
use truapi_worker_module::abi;

use crate::{
	Trap, WorkerStop,
	engine_usage::EngineUsage,
	session::{FailedStart, GuestEngine},
};

/// Bytes in one page of wasm memory.
const PAGE_BYTES: u64 = 64 << 10;

/// Most pages a 32-bit wasm memory can have.
const MAX_PAGES: u64 = 1 << 16;

/// What the module's memory holds beside the script's heap: the guest's own stack of
/// 4 MiB, and 8 MiB for QuickJS's code and tables, the guest's own heap and buffers in
/// transit.
const MEMORY_BESIDE_HEAP_BYTES: u64 = 12 << 20;

/// The instance `shim.c` allocates.
#[repr(C)]
struct Instance {
	_opaque: [u8; 0],
}

unsafe extern "C" {
	fn truapi_worker_sandbox_init();
	fn truapi_worker_sandbox_new(context: *const c_void, max_pages: u64) -> *mut Instance;
	fn truapi_worker_sandbox_free(instance: *mut Instance);
	fn truapi_worker_sandbox_memory_bytes(instance: *mut Instance) -> u64;
	fn truapi_worker_sandbox_deepest_call_depth() -> u32;
	fn truapi_worker_sandbox_max_call_depth() -> u32;
	fn truapi_worker_sandbox_start(
		instance: *mut Instance,
		heap_bytes: u32,
		stack_bytes: u32,
		hour12: u32,
		entry: *const u8,
		len: u32,
		time_zone: *const u8,
		time_zone_len: u32,
		outcome: *mut u32,
	) -> u32;
	fn truapi_worker_sandbox_deliver(instance: *mut Instance, frame: *const u8, len: u32) -> u32;
	fn truapi_worker_sandbox_fire_timer(instance: *mut Instance, id: u32) -> u32;
	fn truapi_worker_sandbox_complete_request(
		instance: *mut Instance,
		id: u32,
		outcome: *const u8,
		len: u32,
	) -> u32;
}

/// What the guest's imports reach.
struct Context {
	host: Rc<dyn GuestHost>,
	/// The module the guest asked the length of, until it reads it.
	module: RefCell<Option<Vec<u8>>>,
	start_error: RefCell<Option<String>>,
}

/// A started guest in its own wasm memory.
pub struct Sandbox {
	instance: NonNull<Instance>,
	memory_limit_bytes: u64,
	/// What the instance's imports reach. The instance holds its address.
	context: Rc<Context>,
}

impl<G: GuestHost + 'static> GuestEngine<G> for Sandbox {
	/// The translated guest nests at most the calls `build.rs` allows, and this holds
	/// that many of its largest frames.
	const THREAD_STACK_BYTES: usize = 16 << 20;

	/// The module's memory may grow to the script's heap limit and what the engine needs
	/// beside it, so a guest that ignores its own heap limit is still bounded.
	fn start(
		host: Rc<G>,
		limits: &GuestLimits,
		time: &TimeSettings,
		entry: &str,
	) -> Result<Self, FailedStart> {
		static INIT: Once = Once::new();
		// SAFETY: the runtime's one-time setup takes nothing, and `Once` runs it once.
		INIT.call_once(|| unsafe { truapi_worker_sandbox_init() });

		let unstarted = |error| FailedStart { reason: WorkerStop::StartFailed(error), usage: None };
		let too_large = || unstarted(StartError::InvalidEntry);
		let heap_bytes = u32::try_from(limits.heap_bytes).unwrap_or(u32::MAX);
		let stack_bytes = u32::try_from(limits.stack_bytes).unwrap_or(u32::MAX);
		let entry_len = u32::try_from(entry.len()).map_err(|_| too_large())?;
		let time_zone_len = u32::try_from(time.time_zone.len()).map_err(|_| too_large())?;
		let max_pages = (u64::from(heap_bytes) + MEMORY_BESIDE_HEAP_BYTES)
			.div_ceil(PAGE_BYTES)
			.min(MAX_PAGES);

		let context =
			Rc::new(Context { host, module: RefCell::new(None), start_error: RefCell::new(None) });
		// SAFETY: the sandbox keeps `context` until after it frees the instance, so the
		// address the instance stores stays valid for its whole life.
		let instance = unsafe { truapi_worker_sandbox_new(Rc::as_ptr(&context).cast(), max_pages) };
		let instance = NonNull::new(instance).ok_or_else(|| {
			unstarted(StartError::Engine("the sandbox could not be created".to_string()))
		})?;
		let sandbox = Self { instance, memory_limit_bytes: max_pages * PAGE_BYTES, context };

		let mut outcome = abi::START_ENGINE;
		// SAFETY: the instance is live, `entry`, the time zone and `outcome` outlive the
		// call, and each length is that of the bytes before it.
		let trap = unsafe {
			truapi_worker_sandbox_start(
				sandbox.instance.as_ptr(),
				heap_bytes,
				stack_bytes,
				time.hour12.into(),
				entry.as_ptr(),
				entry_len,
				time.time_zone.as_ptr(),
				time_zone_len,
				&raw mut outcome,
			)
		};
		let reported = sandbox.context.start_error.take().unwrap_or_default();
		let reason = match (Trap::from_code(trap), outcome) {
			(Some(trap), _) => WorkerStop::Trapped(trap),
			(None, abi::STARTED) => return Ok(sandbox),
			(None, abi::START_INVALID_ENTRY) => WorkerStop::StartFailed(StartError::InvalidEntry),
			(None, abi::START_ENTRY) => WorkerStop::StartFailed(StartError::Entry(reported)),
			(None, _) => WorkerStop::StartFailed(StartError::Engine(reported)),
		};
		Err(FailedStart { reason, usage: Some(sandbox.usage()) })
	}

	fn deliver_frame(&self, frame: Vec<u8>) -> Result<(), Trap> {
		// A frame the guest's address space cannot hold cannot be delivered.
		let len = u32::try_from(frame.len()).map_err(|_| Trap::OutOfBounds)?;
		// SAFETY: the instance is live, and the pointer and length describe `frame`.
		let trap =
			unsafe { truapi_worker_sandbox_deliver(self.instance.as_ptr(), frame.as_ptr(), len) };
		Trap::from_code(trap).map_or(Ok(()), Err)
	}

	fn fire_timer(&self, id: u32) -> Result<(), Trap> {
		// SAFETY: the instance is live.
		let trap = unsafe { truapi_worker_sandbox_fire_timer(self.instance.as_ptr(), id) };
		Trap::from_code(trap).map_or(Ok(()), Err)
	}

	fn complete_request(
		&self,
		id: u32,
		outcome: Result<HttpResponse, HttpFailure>,
	) -> Result<(), Trap> {
		let outcome = abi::http::encode_outcome(&outcome);
		// An outcome the guest's address space cannot hold cannot be delivered.
		let len = u32::try_from(outcome.len()).map_err(|_| Trap::OutOfBounds)?;
		// SAFETY: the instance is live, and the pointer and length describe `outcome`.
		let trap = unsafe {
			truapi_worker_sandbox_complete_request(
				self.instance.as_ptr(),
				id,
				outcome.as_ptr(),
				len,
			)
		};
		Trap::from_code(trap).map_or(Ok(()), Err)
	}

	fn usage(&self) -> Option<EngineUsage> {
		Some(Self::usage(self))
	}
}

impl Sandbox {
	fn usage(&self) -> EngineUsage {
		// SAFETY: the instance is live.
		let memory_bytes = unsafe { truapi_worker_sandbox_memory_bytes(self.instance.as_ptr()) };
		// SAFETY: the peak is the calling thread's. A `Sandbox` is not `Send`, so this is
		// the thread that created the instance and runs it.
		let deepest_call = unsafe { truapi_worker_sandbox_deepest_call_depth() };
		// SAFETY: the function takes nothing and returns a constant.
		let call_limit = unsafe { truapi_worker_sandbox_max_call_depth() };
		let memory_limit_bytes = self.memory_limit_bytes;
		EngineUsage { memory_bytes, memory_limit_bytes, deepest_call, call_limit }
	}
}

impl Drop for Sandbox {
	fn drop(&mut self) {
		// SAFETY: `truapi_worker_sandbox_new` returned the instance and nothing freed it.
		unsafe { truapi_worker_sandbox_free(self.instance.as_ptr()) }
	}
}

impl Trap {
	/// The trap the wasm2c runtime numbers `code`, or `None` for no trap.
	fn from_code(code: u32) -> Option<Self> {
		match code {
			0 => None,
			1 => Some(Self::OutOfBounds),
			5 => Some(Self::Unreachable),
			10 => Some(Self::StackExhausted),
			other => Some(Self::Other(other)),
		}
	}
}

/// The context `shim.c` passes back to a callback.
///
/// # Safety
///
/// `context` is the address given to `truapi_worker_sandbox_new`, and its sandbox is live.
unsafe fn context<'a>(context: *const c_void) -> &'a Context {
	// SAFETY: the caller passes the address of the `Context` its live sandbox owns.
	unsafe { &*context.cast::<Context>() }
}

/// The `len` bytes of guest memory at `bytes`.
///
/// # Safety
///
/// `shim.c` checked that the range lies inside the guest's memory, which no one resizes
/// during the callback.
unsafe fn guest_bytes<'a>(bytes: *const u8, len: usize) -> &'a [u8] {
	// SAFETY: the caller passes a range `shim.c` checked.
	unsafe { slice::from_raw_parts(bytes, len) }
}

/// The `len` bytes of guest memory at `bytes`, to write.
///
/// # Safety
///
/// As [`guest_bytes`], and nothing else refers to the range during the callback.
unsafe fn guest_bytes_mut<'a>(bytes: *mut u8, len: usize) -> &'a mut [u8] {
	// SAFETY: the caller passes a range `shim.c` checked.
	unsafe { slice::from_raw_parts_mut(bytes, len) }
}

// The callbacks `shim.c` calls for the guest's imports.

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_send_frame(host: *const c_void, frame: *const u8, len: usize) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let frame = unsafe { guest_bytes(frame, len) };
	host.host.send_frame(frame);
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_module_len(
	host: *const c_void,
	name: *const u8,
	len: usize,
) -> u32 {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let name = unsafe { guest_bytes(name, len) };
	let source = core::str::from_utf8(name).ok().and_then(|name| host.host.load_module(name));
	let announced = source
		.as_ref()
		.and_then(|source| u32::try_from(source.len()).ok())
		.filter(|len| *len != abi::NO_MODULE);
	host.module.replace(announced.and(source));
	announced.unwrap_or(abi::NO_MODULE)
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_module_read(host: *const c_void, into: *mut u8, len: usize) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let into = unsafe { guest_bytes_mut(into, len) };
	if let Some(source) = host.module.take() {
		let copied = source.len().min(into.len());
		into[..copied].copy_from_slice(&source[..copied]);
	}
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_set_timer(host: *const c_void, id: u32, delay_ms: f64) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	host.host.set_timer(id, delay_ms);
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_clear_timer(host: *const c_void, id: u32) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	host.host.clear_timer(id);
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_now_ms(host: *const c_void) -> f64 {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	host.host.now_ms()
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_fill_random(host: *const c_void, bytes: *mut u8, len: usize) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let bytes = unsafe { guest_bytes_mut(bytes, len) };
	host.host.fill_random(bytes);
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_log(
	host: *const c_void,
	level: u32,
	message: *const u8,
	len: usize,
) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let message = unsafe { guest_bytes(message, len) };
	let level = match level {
		abi::LOG_DEBUG => LogLevel::Debug,
		abi::LOG_INFO => LogLevel::Info,
		abi::LOG_WARN => LogLevel::Warn,
		_ => LogLevel::Error,
	};
	host.host.log(level, &String::from_utf8_lossy(message));
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_should_interrupt(host: *const c_void) -> u32 {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	u32::from(host.host.should_interrupt())
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_start_error(
	host: *const c_void,
	message: *const u8,
	len: usize,
) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let message = unsafe { guest_bytes(message, len) };
	host.start_error.replace(Some(String::from_utf8_lossy(message).into_owned()));
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_start_request(
	host: *const c_void,
	id: u32,
	request: *const u8,
	len: usize,
) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let request = unsafe { guest_bytes(request, len) };
	// The guest wrote these bytes, so a guest at fault may have written anything. Its
	// script then waits for an answer that never comes, which harms only that script.
	if let Some(request) = abi::http::decode_request(request) {
		host.host.start_request(id, request);
	}
}
