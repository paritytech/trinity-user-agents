//! The product storage key format, read for native hosts.

use crate::{
	platform::{ProductId, ProductStorageKey},
	stack::without_stack_key_prefix,
};

/// The product owning `key`, a key or a key prefix the core hands a host's
/// product storage, or `None` when `key` is not one.
///
/// A host that keeps one store per product routes each call by it: a granted
/// read names another product's key, and the core reads and clears unscoped
/// keys while it moves their values.
#[uniffi::export]
pub fn product_storage_key_owner(key: String) -> Option<ProductId> {
	ProductStorageKey::owner_of(without_stack_key_prefix(&key))
}
