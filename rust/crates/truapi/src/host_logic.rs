//! Host-agnostic logic the Rust core owns on behalf of every platform host.
//!
//! Platform callbacks are a syscall layer for OS primitives (modals, native
//! storage, URL handler, notification center). Everything else lives here so
//! iOS, Android, and web hosts share one canonical implementation.

// Its `verifiable` steps are native-only; the browser core supplies them from
// the module it loads on demand.
pub mod attestation;
// Only native hosts open a page from a development server.
#[cfg(not(target_arch = "wasm32"))]
pub mod dev_server;
pub mod device_key;
pub mod dotns;
pub mod dotns_gateway;
pub mod entropy;
pub mod features;
pub mod funding;
pub mod funding_providers;
pub mod funding_view;
pub mod keyed_hash;
pub mod pending_session_rotation;
pub mod media_protocol;
pub mod product_account;
pub mod raw_signing;
pub mod root_entropy;
pub mod scanner;
pub mod session;
pub mod session_store;
pub mod session_times;
pub mod sso;
pub mod stack_notice;
pub mod statement_store;
pub mod worker_manifest;
pub mod x25519_seal;
