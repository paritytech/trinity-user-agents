//! What a product worker guest and the code that runs it agree on.
//!
//! A guest is QuickJS and the worker's environment. It reaches everything outside its
//! own JavaScript state through [`GuestHost`], where a sandbox can enforce its boundary.
//! The crate holds that interface and the values that cross it, and links no QuickJS.
//!
//! A guest built as a wasm module exchanges numbers with its host. [`LogLevel`],
//! [`StartOutcome`] and [`NO_MODULE`] are those numbers.

mod guest_host;
mod start;

pub use guest_host::{GuestHost, LogLevel};
pub use start::{GuestLimits, StartError, StartOutcome};

/// What a wasm guest's `module_len` import returns for a module the host cannot supply.
pub const NO_MODULE: u32 = u32::MAX;
