//! What starting a guest takes and how it fails.

use core::fmt;

/// What QuickJS enforces on the script from inside.
pub struct GuestLimits {
	/// Largest size of the QuickJS heap. Past it an allocation throws an out-of-memory
	/// error the script can catch.
	pub heap_bytes: usize,
	/// Deepest the JavaScript stack may grow before QuickJS throws a `RangeError`.
	pub stack_bytes: usize,
}

/// How the user's device shows time, which a script reads through `Intl.DateTimeFormat`.
///
/// The local time of a `Date` is not from here. QuickJS asks the C library it is linked
/// with, whose time zone is the process's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeSettings {
	/// The device's time zone as an IANA name, such as `Europe/Berlin`.
	pub time_zone: String,
	/// Whether the device counts the hours of a day as twice twelve.
	pub hour12: bool,
}

/// Why a guest did not start.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum StartError {
	/// The entry is not a path inside the worker's folder.
	InvalidEntry,
	/// QuickJS or the worker environment could not be set up. Carries QuickJS's error.
	Engine(String),
	/// The entry module could not be loaded, or threw while evaluating. Carries the
	/// script's error.
	Entry(String),
}

impl fmt::Display for StartError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::InvalidEntry => {
				formatter.write_str("the entry is not a path in the worker's folder")
			},
			Self::Engine(error) => write!(formatter, "QuickJS could not be set up: {error}"),
			Self::Entry(error) => write!(formatter, "the entry module failed: {error}"),
		}
	}
}
