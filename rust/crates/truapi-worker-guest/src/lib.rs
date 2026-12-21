//! QuickJS and the environment a product worker's code runs in.
//!
//! `Guest` evaluates a worker's entry module and keeps its JavaScript state. Everything
//! else it uses comes through [`GuestHost`]: frames, module sources, timers, the clock,
//! random bytes, log lines and the question whether to stop. A sandbox can enforce its
//! boundary at that interface, because this crate opens no file, starts no thread and
//! reads no clock itself.
//!
//! The script finds timers, `queueMicrotask`, `console`, `performance.now`,
//! `crypto.getRandomValues`, `TextEncoder`, `TextDecoder` and the frame channel as
//! `__HOST_API_TRANSPORT__`, where `getClientSync()` in `@parity/truapi` looks for it.
//! The web APIs a worker does not get are defined, and each throws `ApiUnavailableError`
//! when the script uses it.
//!
//! Without the `quickjs` feature the crate is only that interface and the types around
//! it, for a build that runs the guest as a wasm module and links no QuickJS of its own.

#[cfg(feature = "quickjs")]
mod environment;
#[cfg(feature = "quickjs")]
mod guest;
mod guest_host;
#[cfg(feature = "quickjs")]
mod modules;
#[cfg(feature = "quickjs")]
mod rejections;
mod start;

#[cfg(feature = "quickjs")]
pub use guest::Guest;
pub use guest_host::{GuestHost, LogLevel};
pub use start::{GuestLimits, StartError};
