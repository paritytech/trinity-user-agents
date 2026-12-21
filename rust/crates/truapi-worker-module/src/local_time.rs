//! Local time for the code linked into the module.
//!
//! The module's C library knows no time zone and answers every local time in UTC.
//! `build.rs` has the linker send each call of `localtime_r` to the function here, which
//! asks the host for the offset. QuickJS finds the local time of a `Date` this way.

// The function takes the place of a C one, so it reads and writes through C pointers.
#![allow(unsafe_code)]

#[link(wasm_import_module = "host")]
unsafe extern "C" {
	fn utc_offset_seconds(time: i64) -> i32;
}

/// # Safety
///
/// `time` and `local` must be valid, as `localtime_r` requires of its caller.
#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_localtime_r(
	time: *const libc::time_t,
	local: *mut libc::tm,
) -> *mut libc::tm {
	// SAFETY: the caller passes pointers that are valid for `localtime_r`, and the
	// import takes a plain number.
	unsafe {
		let offset = utc_offset_seconds(*time);
		let shifted = (*time).saturating_add(offset.into());
		if libc::gmtime_r(&shifted, local).is_null() {
			return core::ptr::null_mut();
		}
		(*local).__tm_gmtoff = offset;
		local
	}
}
