//! Unix-time source shared by the statement builders and readers.

/// Current unix time in seconds, used to stamp outgoing statement expiries
/// and to gate inbound statement freshness. Trusts the local clock on both
/// native and wasm targets.
#[cfg(not(target_arch = "wasm32"))]
pub fn current_unix_secs() -> u64 {
	use std::time::{SystemTime, UNIX_EPOCH};

	SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Current unix time in seconds, sourced from the installed host environment.
///
/// # Panics
/// Panics if the host has not installed the runtime environment.
#[cfg(target_arch = "wasm32")]
pub fn current_unix_secs() -> u64 {
	current_unix_millis() / 1000
}

/// Current unix time in milliseconds.
#[cfg(not(target_arch = "wasm32"))]
pub fn current_unix_millis() -> u64 {
	use std::time::{SystemTime, UNIX_EPOCH};

	u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis())
		.unwrap_or(u64::MAX)
}

/// Current unix time in milliseconds, sourced from the installed host environment.
///
/// # Panics
/// Panics if the host has not installed the runtime environment.
#[cfg(target_arch = "wasm32")]
pub fn current_unix_millis() -> u64 {
	crate::runtime_environment::host()
		.expect("the host installs its environment before using the runtime")
		.unix_time_millis()
}
