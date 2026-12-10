//! Runs the shared crypto vectors through generated WASM bindings.

#![cfg(target_arch = "wasm32")]

#[path = "../crypto_vectors.rs"]
mod vectors;

pub use vectors::*;
