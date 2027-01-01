//! QuickJS and the environment a product worker's code runs in.
//!
//! `Guest` evaluates a worker's entry module and keeps its JavaScript state. Everything
//! else it uses comes through `GuestHost` in `truapi-worker-abi`: frames, module sources,
//! timers, the clock, random bytes, log lines, the requests `fetch` makes and the question
//! whether to stop. A sandbox can enforce its boundary at that interface, because this
//! crate opens no file, starts no thread and reads no clock itself. QuickJS asks the C
//! library it is linked with for the local time of a `Date`, and for nothing else.
//!
//! The script finds timers, `queueMicrotask`, `console`, `performance.now`,
//! `crypto.getRandomValues`, `TextEncoder`, `TextDecoder`, `URL`, `URLSearchParams`,
//! `Event`, `EventTarget`, `AbortController`, `AbortSignal`, `fetch` with `Headers`,
//! `Request` and `Response`, `Intl.DateTimeFormat` in English with the device's hour cycle
//! from `TimeSettings`, and the frame channel as `__HOST_API_TRANSPORT__`. `URL`
//! parses with the `url` crate, inside the guest. `window` is the global object, so
//! `getClientSync()` in `@parity/truapi` finds the channel on `window`, where it looks.
//! The DOM, storage and `WebAssembly` are undefined. `WebSocket`, `XMLHttpRequest` and
//! `EventSource` are defined and throw `ApiUnavailableError` when called.

mod environment;
mod guest;
mod modules;
mod rejections;
mod url_bindings;

pub use guest::Guest;
