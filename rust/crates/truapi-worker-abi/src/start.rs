//! What starting a guest takes and how it fails.

use core::fmt;

use derive_more::TryFrom;

/// What QuickJS enforces on the script from inside.
pub struct GuestLimits {
	/// Largest size of the QuickJS heap. Past it an allocation throws an out-of-memory
	/// error the script can catch.
	pub heap_bytes: usize,
	/// Deepest the JavaScript stack may grow before QuickJS throws a `RangeError` the
	/// script can catch.
	///
	/// QuickJS applies it only where it can measure its stack. Built as a wasm module it
	/// cannot and ignores the limit, so there the module's host has to bound how deep the
	/// script's calls nest.
	pub stack_bytes: usize,
}

/// How the user's device shows time, which a script reads through `Intl.DateTimeFormat`.
///
/// The local time of a `Date` is not from here. QuickJS asks the C library it is linked
/// with, whose time zone is the process's.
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

/// How starting a guest ended, as the number a wasm guest's `guest_start` returns.
///
/// The number carries no error text. A wasm guest passes that to its `start_error`
/// import before it returns.
#[derive(TryFrom)]
#[try_from(repr)]
#[repr(u32)]
pub enum StartOutcome {
	/// The entry module and its promise jobs have run.
	Started = 0,
	/// [`StartError::InvalidEntry`].
	InvalidEntry = 1,
	/// [`StartError::Engine`].
	Engine = 2,
	/// [`StartError::Entry`].
	Entry = 3,
}

impl From<&StartError> for StartOutcome {
	fn from(error: &StartError) -> Self {
		match error {
			StartError::InvalidEntry => Self::InvalidEntry,
			StartError::Engine(_) => Self::Engine,
			StartError::Entry(_) => Self::Entry,
		}
	}
}

impl StartOutcome {
	/// The result this outcome stands for, with `error` as the text of a failure.
	pub fn into_result(self, error: String) -> Result<(), StartError> {
		match self {
			Self::Started => Ok(()),
			Self::InvalidEntry => Err(StartError::InvalidEntry),
			Self::Engine => Err(StartError::Engine(error)),
			Self::Entry => Err(StartError::Entry(error)),
		}
	}
}

#[cfg(test)]
mod tests;
