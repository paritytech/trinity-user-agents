//! QuickJS and the environment a product worker's code runs in.
//!
//! `Guest` evaluates a worker's entry module and keeps its JavaScript state. Everything
//! else it uses comes through [`GuestHost`]: frames, module sources, timers, the clock,
//! random bytes, log lines, the requests `fetch` makes and the question whether to stop.
//! A sandbox can enforce its boundary at that interface, because this crate opens no
//! file, starts no thread and reads no clock itself. QuickJS asks the C library it is
//! linked with for the local time of a `Date`, and for nothing else.
//!
//! The script finds timers, `queueMicrotask`, `console`, `performance.now`,
//! `crypto.getRandomValues`, `TextEncoder`, `TextDecoder`, `URL`, `URLSearchParams`,
//! `Event`, `EventTarget`, `AbortController`, `AbortSignal`, `fetch` with `Headers`,
//! `Request` and `Response`, `Intl.DateTimeFormat` in English with the device's hour cycle
//! from [`TimeSettings`], and the frame channel as `__HOST_API_TRANSPORT__`. `URL`
//! parses with the `url` crate, inside the guest. `window` is the global object, so
//! `getClientSync()` in `@parity/truapi` finds the channel on `window`, where it looks.
//! The DOM, storage and `WebAssembly` are undefined. `WebSocket`, `XMLHttpRequest` and
//! `EventSource` are defined and throw `ApiUnavailableError` when called.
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
mod url_bindings;

#[cfg(feature = "quickjs")]
pub use guest::Guest;
pub use guest_host::{GuestHost, HttpFailure, HttpRequest, HttpResponse, LogLevel};
pub use start::{GuestLimits, StartError, TimeSettings};
