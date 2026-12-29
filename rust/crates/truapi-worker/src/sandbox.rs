//! The guest as a wasm module translated to C, behind a safe interface.
//!
//! `sandbox/shim.c` instantiates the translated module, checks every address the guest
//! passes against its memory, and returns a trap as a number. This module is the Rust
//! side of that file.

// The translated guest and its host callbacks are foreign functions.
#![allow(unsafe_code)]

use core::{cell::RefCell, ffi::c_void, ptr::NonNull, slice};
use std::{borrow::Cow, rc::Rc, sync::Once};

use truapi_worker_guest::{GuestHost, GuestLimits, LogLevel, StartError};
use truapi_worker_module::abi;

use crate::{
	Trap, WorkerStop,
	session::{GuestEngine, MAX_TEXT_BYTES},
};

/// Bytes in one page of wasm memory.
const PAGE_BYTES: u64 = 64 << 10;

/// Most pages a 32-bit wasm memory can have.
const MAX_PAGES: u64 = 1 << 16;

/// What the module's memory holds beside the script's heap: QuickJS's code and tables,
/// the guest's own stack and heap, and buffers in transit.
const MEMORY_BESIDE_HEAP_BYTES: u64 = 8 << 20;

/// Most bytes of a text the host reads from the guest.
///
/// It is one character past [`MAX_TEXT_BYTES`], so that the session still marks a log
/// line cut here. The error of a start or an entry that failed is cut here with no mark.
const MAX_TEXT_READ_BYTES: usize = MAX_TEXT_BYTES + 4;

/// The instance `shim.c` allocates.
#[repr(C)]
struct Instance {
	_opaque: [u8; 0],
}

unsafe extern "C" {
	fn truapi_worker_sandbox_init();
	fn truapi_worker_sandbox_new(context: *const c_void, max_pages: u64) -> *mut Instance;
	fn truapi_worker_sandbox_free(instance: *mut Instance);
	fn truapi_worker_sandbox_start(
		instance: *mut Instance,
		heap_bytes: u32,
		stack_bytes: u32,
		entry: *const u8,
		len: u32,
		outcome: *mut u32,
	) -> u32;
	fn truapi_worker_sandbox_deliver(instance: *mut Instance, frame: *const u8, len: u32) -> u32;
	fn truapi_worker_sandbox_fire_timer(instance: *mut Instance, id: u32) -> u32;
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
	/// What the instance's imports reach. The instance holds its address.
	context: Rc<Context>,
}

impl<G: GuestHost + 'static> GuestEngine<G> for Sandbox {
	/// The translated guest nests at most the calls `build.rs` allows, and this holds
	/// that many of its largest frames.
	const THREAD_STACK_BYTES: usize = 8 << 20;

	/// The module's memory may grow to the script's heap limit and what the engine needs
	/// beside it, so a guest that ignores its own heap limit is still bounded.
	fn start(host: Rc<G>, limits: &GuestLimits, entry: &str) -> Result<Self, WorkerStop> {
		static INIT: Once = Once::new();
		// SAFETY: the runtime's one-time setup takes nothing, and `Once` runs it once.
		INIT.call_once(|| unsafe { truapi_worker_sandbox_init() });

		let too_large = || WorkerStop::StartFailed(StartError::InvalidEntry);
		let heap_bytes = u32::try_from(limits.heap_bytes).unwrap_or(u32::MAX);
		let stack_bytes = u32::try_from(limits.stack_bytes).unwrap_or(u32::MAX);
		let entry_len = u32::try_from(entry.len()).map_err(|_| too_large())?;
		let max_pages = (u64::from(heap_bytes) + MEMORY_BESIDE_HEAP_BYTES)
			.div_ceil(PAGE_BYTES)
			.min(MAX_PAGES);

		let context =
			Rc::new(Context { host, module: RefCell::new(None), start_error: RefCell::new(None) });
		// SAFETY: the sandbox keeps `context` until after it frees the instance, so the
		// address the instance stores stays valid for its whole life.
		let instance = unsafe { truapi_worker_sandbox_new(Rc::as_ptr(&context).cast(), max_pages) };
		let instance = NonNull::new(instance).ok_or_else(|| {
			let reason = "the sandbox could not be created".to_string();
			WorkerStop::StartFailed(StartError::Engine(reason))
		})?;
		let sandbox = Self { instance, context };

		let mut outcome = abi::START_ENGINE;
		// SAFETY: the instance is live, `entry` and `outcome` outlive the call, and the
		// length is `entry`'s.
		let trap = unsafe {
			truapi_worker_sandbox_start(
				sandbox.instance.as_ptr(),
				heap_bytes,
				stack_bytes,
				entry.as_ptr(),
				entry_len,
				&raw mut outcome,
			)
		};
		Trap::from_code(trap).map_or(Ok(()), |trap| Err(WorkerStop::Trapped(trap)))?;
		let reported = sandbox.context.start_error.take().unwrap_or_default();
		match outcome {
			abi::STARTED => Ok(sandbox),
			abi::START_INVALID_ENTRY => Err(WorkerStop::StartFailed(StartError::InvalidEntry)),
			abi::START_ENTRY => Err(WorkerStop::StartFailed(StartError::Entry(reported))),
			_ => Err(WorkerStop::StartFailed(StartError::Engine(reported))),
		}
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

/// The text at the start of `bytes`, which the guest chose the length of.
///
/// A byte that is not UTF-8 becomes three, so the host reads at most [`MAX_TEXT_READ_BYTES`]
/// and a guest cannot have it allocate several times the guest's own memory.
fn guest_text(bytes: &[u8]) -> Cow<'_, str> {
	String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_TEXT_READ_BYTES)])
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
	host.host.log(level, &guest_text(message));
}

#[unsafe(no_mangle)]
extern "C" fn truapi_worker_sandbox_entry_failed(
	host: *const c_void,
	message: *const u8,
	len: usize,
) {
	// SAFETY: `shim.c` passes the context of the live sandbox that made this call.
	let host = unsafe { context(host) };
	// SAFETY: `shim.c` checked that the range lies inside the guest's memory.
	let message = unsafe { guest_bytes(message, len) };
	host.host.entry_failed(&guest_text(message));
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
	host.start_error.replace(Some(guest_text(message).into_owned()));
}

#[cfg(test)]
mod tests;
