//! `localtime_r` for the code linked into the module, whose C library knows no time zone.
//!
//! `build.rs` lists it among the functions the crate overrides.

// The function takes the place of a C one, so it reads and writes through C pointers.
#![allow(unsafe_code)]

use crate::imports::Imports;

/// # Safety
///
/// `time` and `local` must be valid, as `localtime_r` requires of its caller.
#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_localtime_r(
	time: *const libc::time_t,
	local: *mut libc::tm,
) -> *mut libc::tm {
	// SAFETY: the caller passes a `time` that is valid to read.
	let time = unsafe { *time };
	let offset = Imports::utc_offset_seconds(time);
	let shifted = time.saturating_add(i64::from(offset));
	// SAFETY: `shifted` lives through the call, and the caller passes a `local` that is
	// valid to write.
	let filled = unsafe { libc::gmtime_r(&raw const shifted, local) };
	if !filled.is_null() {
		// SAFETY: `gmtime_r` returned `local`, which it has just filled.
		unsafe { (*filled).__tm_gmtoff = offset };
	}
	filled
}
