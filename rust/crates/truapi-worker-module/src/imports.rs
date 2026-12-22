//! The module's host, reached through the imports of the wasm module `host`.

// Every import is a foreign function, which only unsafe code can call.
#![allow(unsafe_code)]

use truapi_worker_guest::{GuestHost, HttpRequest, LogLevel};

use crate::abi;

#[link(wasm_import_module = "host")]
unsafe extern "C" {
	fn send_frame(frame: *const u8, len: usize);
	fn module_len(name: *const u8, name_len: usize) -> u32;
	fn module_read(into: *mut u8, len: usize);
	fn set_timer(id: u32, delay_ms: f64);
	fn clear_timer(id: u32);
	fn now_ms() -> f64;
	fn fill_random(bytes: *mut u8, len: usize);
	fn log(level: u32, message: *const u8, len: usize);
	fn should_interrupt() -> u32;
	fn start_error(message: *const u8, len: usize);
	fn start_request(id: u32, request: *const u8, len: usize);
	fn utc_offset_seconds(time: i64) -> i32;
}

/// How far the local time of the host's process is ahead of UTC at `time`, which counts
/// seconds since 1970.
pub fn local_utc_offset_seconds(time: i64) -> i32 {
	// SAFETY: the import takes a plain number.
	unsafe { utc_offset_seconds(time) }
}

/// The host on the other side of the module's imports.
pub struct Imports;

impl Imports {
	/// Tell the host why the guest did not start.
	pub fn start_error(message: &str) {
		// SAFETY: the pointer and length describe `message`, which outlives the call.
		unsafe { start_error(message.as_ptr(), message.len()) }
	}
}

impl GuestHost for Imports {
	fn send_frame(&self, frame: &[u8]) {
		// SAFETY: the pointer and length describe `frame`, which outlives the call.
		unsafe { send_frame(frame.as_ptr(), frame.len()) }
	}

	fn load_module(&self, name: &str) -> Option<Vec<u8>> {
		// SAFETY: the pointer and length describe `name`, which outlives the call.
		let len = unsafe { module_len(name.as_ptr(), name.len()) };
		if len == abi::NO_MODULE {
			return None;
		}
		let mut source = vec![0; usize::try_from(len).ok()?];
		// SAFETY: the pointer and length describe `source`, which the host fills.
		unsafe { module_read(source.as_mut_ptr(), source.len()) };
		Some(source)
	}

	fn set_timer(&self, id: u32, delay_ms: f64) {
		// SAFETY: the import takes plain numbers.
		unsafe { set_timer(id, delay_ms) }
	}

	fn clear_timer(&self, id: u32) {
		// SAFETY: the import takes a plain number.
		unsafe { clear_timer(id) }
	}

	fn now_ms(&self) -> f64 {
		// SAFETY: the import takes nothing.
		unsafe { now_ms() }
	}

	fn fill_random(&self, bytes: &mut [u8]) {
		// SAFETY: the pointer and length describe `bytes`, which the host fills.
		unsafe { fill_random(bytes.as_mut_ptr(), bytes.len()) }
	}

	fn log(&self, level: LogLevel, message: &str) {
		let level = match level {
			LogLevel::Debug => abi::LOG_DEBUG,
			LogLevel::Info => abi::LOG_INFO,
			LogLevel::Warn => abi::LOG_WARN,
			LogLevel::Error => abi::LOG_ERROR,
		};
		// SAFETY: the pointer and length describe `message`, which outlives the call.
		unsafe { log(level, message.as_ptr(), message.len()) }
	}

	fn start_request(&self, id: u32, request: HttpRequest) {
		let request = abi::http::encode_request(&request);
		// SAFETY: the pointer and length describe `request`, which outlives the call.
		unsafe { start_request(id, request.as_ptr(), request.len()) }
	}

	fn should_interrupt(&self) -> bool {
		// SAFETY: the import takes nothing.
		unsafe { should_interrupt() != 0 }
	}
}
