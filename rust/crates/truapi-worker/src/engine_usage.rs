//! How much of its engine's bounds a guest has used.

use core::fmt;

/// What a guest has used of the bounds its engine holds it to.
///
/// Neither figure ever falls: an engine reports the most its guest has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, derive_more::Display)]
#[display(
	"the worker's memory reached {} of {} MiB, and its calls nested {deepest_call} deep of {call_limit}",
	Mebibytes(*memory_bytes),
	Mebibytes(*memory_limit_bytes)
)]
pub struct EngineUsage {
	/// Bytes of memory the guest holds, script heap included.
	pub memory_bytes: u64,
	/// Bytes its memory may grow to.
	pub memory_limit_bytes: u64,
	/// Deepest its calls have nested.
	pub deepest_call: u32,
	/// How deep its calls may nest.
	pub call_limit: u32,
}

/// A size in bytes, written in mebibytes to one decimal, rounded down.
struct Mebibytes(u64);

impl fmt::Display for Mebibytes {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		const MEBIBYTE: u64 = 1 << 20;
		write!(f, "{}.{}", self.0 / MEBIBYTE, self.0 % MEBIBYTE * 10 / MEBIBYTE)
	}
}

#[cfg(test)]
mod tests;
