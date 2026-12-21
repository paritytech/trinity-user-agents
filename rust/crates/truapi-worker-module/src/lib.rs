//! The product worker guest as a WebAssembly module.
//!
//! Built for `wasm32-wasip1`, the crate is `truapi-worker-guest` with its host served by
//! the imports of the wasm module `host`, and the guest's methods as exports. The code
//! that instantiates the module is its host. Nothing in the module reaches outside its
//! own memory except through those imports and the WASI calls its C library makes. That
//! library has no time zones, so the module takes its local time from the host too. On
//! any other target the crate holds only [`abi`], the numbers and encodings both sides
//! agree on.
//!
//! The host passes bytes in by asking the export `guest_alloc` for a buffer in the
//! module's memory, filling it, and handing it to the export that consumes it.

pub mod abi;

#[cfg(target_arch = "wasm32")]
mod exports;
#[cfg(target_arch = "wasm32")]
mod imports;
#[cfg(target_arch = "wasm32")]
mod local_time;
