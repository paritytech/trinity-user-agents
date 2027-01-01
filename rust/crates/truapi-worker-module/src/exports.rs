//! The guest's methods as the module's exports.

// An export takes ownership of a buffer by its address, which only unsafe code can do.
#![allow(unsafe_code)]

use core::cell::RefCell;
use std::rc::Rc;

use truapi_worker_abi::{
	GuestLimits, HttpFailure, LogLevel, StartError, StartOutcome, TimeSettings, http,
};
use truapi_worker_guest::Guest;

use crate::imports::Imports;

thread_local! {
	/// The one guest of this instance. A host makes an instance per worker.
	static GUEST: RefCell<Option<Guest<Imports>>> = const { RefCell::new(None) };
}

/// Allocate `len` bytes for the host to fill, and return their address.
///
/// The host hands the buffer to the export that consumes it, which frees it.
#[unsafe(no_mangle)]
pub extern "C" fn guest_alloc(len: usize) -> *mut u8 {
	Box::into_raw(vec![0_u8; len].into_boxed_slice()).cast()
}

/// Take back a buffer `guest_alloc` returned.
fn owned(bytes: *mut u8, len: usize) -> Vec<u8> {
	// SAFETY: the host passes an address `guest_alloc(len)` returned and passes it once,
	// so this is the boxed slice made there. A host that breaks this corrupts only the
	// module's own memory.
	unsafe { Box::from_raw(core::ptr::slice_from_raw_parts_mut(bytes, len)) }.into_vec()
}

/// Start the guest on the entry module named by the `len` bytes at `entry`, for a device
/// whose time zone is named by the `time_zone_len` bytes at `time_zone` and which counts
/// twelve hours when `hour12` is not zero.
///
/// Returns the number of a [`StartOutcome`].
#[unsafe(no_mangle)]
pub extern "C" fn guest_start(
	heap_bytes: usize,
	stack_bytes: usize,
	hour12: u32,
	entry: *mut u8,
	len: usize,
	time_zone: *mut u8,
	time_zone_len: usize,
) -> u32 {
	use truapi_worker_abi::GuestHost;

	// Standard error goes nowhere, so without this a panic reaches the host as a trap
	// alone.
	std::panic::set_hook(Box::new(|panic| {
		Imports.log(LogLevel::Error, &format!("the worker engine {panic}"));
	}));
	let entry = String::from_utf8(owned(entry, len));
	let time_zone = String::from_utf8(owned(time_zone, time_zone_len));
	let Ok(entry) = entry else {
		return StartOutcome::InvalidEntry as u32;
	};
	let Ok(time_zone) = time_zone else {
		Imports::start_error("the name of the time zone is not text");
		return StartOutcome::Engine as u32;
	};
	let limits = GuestLimits { heap_bytes, stack_bytes };
	let time = TimeSettings { time_zone, hour12: hour12 != 0 };
	let outcome = match Guest::start(Rc::new(Imports), &limits, &time, &entry) {
		Ok(guest) => {
			GUEST.with(|slot| slot.replace(Some(guest)));
			StartOutcome::Started
		},
		Err(error) => {
			if let StartError::Engine(text) | StartError::Entry(text) = &error {
				Imports::start_error(text);
			}
			StartOutcome::from(&error)
		},
	};
	outcome as u32
}

/// Hand the script the frame in the `len` bytes at `frame`.
#[unsafe(no_mangle)]
pub extern "C" fn guest_deliver(frame: *mut u8, len: usize) {
	let frame = owned(frame, len);
	with_guest(|guest| guest.deliver_frame(frame));
}

/// Run the callback of timer `id`.
#[unsafe(no_mangle)]
pub extern "C" fn guest_fire_timer(id: u32) {
	with_guest(|guest| guest.fire_timer(id));
}

/// Give the script the outcome of request `id`, encoded in the `len` bytes at `outcome`.
#[unsafe(no_mangle)]
pub extern "C" fn guest_complete_request(id: u32, outcome: *mut u8, len: usize) {
	let outcome = http::decode_outcome(&owned(outcome, len))
		.unwrap_or_else(|| Err(HttpFailure("the host's answer could not be read".to_string())));
	with_guest(|guest| guest.complete_request(id, outcome));
}

fn with_guest(work: impl FnOnce(&Guest<Imports>)) {
	GUEST.with(|slot| {
		if let Some(guest) = slot.borrow().as_ref() {
			work(guest);
		}
	});
}
