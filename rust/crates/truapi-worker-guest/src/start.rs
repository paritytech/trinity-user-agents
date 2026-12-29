//! What starting a guest takes and how it fails.

use core::fmt;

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
