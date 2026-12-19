//! QuickJS and the environment a product worker's code runs in.
//!
//! [`Guest`] evaluates a worker's entry module and keeps its JavaScript state. Everything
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

mod environment;
mod guest;
mod guest_host;
mod modules;
mod rejections;

pub use guest::{Guest, GuestLimits, StartError};
pub use guest_host::{GuestHost, LogLevel};
