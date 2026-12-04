//! Products' remote storage: a file tree per product, kept by one of two
//! backends.
//!
//! [`ProductStorage`] is the entry point. It picks the product's backend,
//! keeps the file tree in web3-storage's `storage-formats` layout through it,
//! encrypted with the product's key, and runs the product's plan.
//!
//! - Capacity keeps the tree in the product's own bucket, reached as the
//!   account [`RemoteStorageKey`] names, through the stack's storage
//!   provider, and pays for it on the Capacity chain.
//! - Levity keeps the tree in Bulletin transactions, signed by the product's
//!   Bulletin allowance account and free under the person's claims.
//!
//! [`RemoteStorageService`] holds what every product runtime of a host
//! shares: the host's [`crate::platform::RemoteStorageHost`], uploads waiting
//! for chunks, and the writes since each bucket's last checkpoint.

mod backend;
mod capacity;
mod chain;
mod cipher;
mod format;
mod key;
mod levity;
mod plan;
mod proofs;
mod provider;
mod routing;
mod service;
mod storage;
mod tree;

pub use key::RemoteStorageKey;
pub use service::RemoteStorageService;
pub use storage::{BulletinAllowances, ProductStorage};

#[cfg(test)]
mod tests;
