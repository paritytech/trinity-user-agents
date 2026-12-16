//! Host-agnostic logic the Rust core owns on behalf of every platform host.
//!
//! Platform callbacks are a syscall layer for OS primitives (modals, native
//! storage, URL handler, notification center). Everything else lives here so
//! iOS, Android, and web hosts share one canonical implementation.

// Links `verifiable` directly, which the browser core loads on demand instead.
#[cfg(not(target_arch = "wasm32"))]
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
pub mod statement_store;
pub mod worker {
	//! Worker demand and transitions reported to the host.

	pub use crate::runtime::worker_manager::{WorkerController, WorkerLedger};

	/// What the host does with a product's worker after demand on it changed.
	#[derive(Debug, Clone, Copy, PartialEq, Eq)]
	#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
	pub enum WorkerTransition {
		/// Demand went from none to some: the host starts the worker.
		Start,
		/// Demand went from some to none: the host may stop the worker.
		Stop,
	}
}
pub mod worker_manifest;
pub mod x25519_seal;
