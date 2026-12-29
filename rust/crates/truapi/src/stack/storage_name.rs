//! The name a host keeps a stack's data apart under.

use sha2::{Digest, Sha256};

const STORAGE_NAME_START: &str = "stack-";

/// A directory-safe name for the stack with `stack_id`.
///
/// `stack_id` is what `trinity_stack::Pointer::stack_id` gives. The name is
/// `stack-` and the first 32 hex digits of its SHA-256.
///
/// A native core puts it before each key it stores for an imported stack. The
/// app keeps that stack's core database and its own data for the stack under
/// it. The bundled stack's data needs no name.
///
/// [`AppIds::chain_id`](super::AppIds::chain_id) names an imported stack's
/// chains with it too, so a change to the name changes those ids.
pub fn stack_storage_name(stack_id: &str) -> String {
	let digest = Sha256::digest(stack_id.as_bytes());
	format!("{STORAGE_NAME_START}{}", hex::encode(&digest[..16]))
}

/// What a native core puts before the storage keys of the stack that
/// [`stack_storage_name`] named `storage_name`.
#[cfg(not(target_arch = "wasm32"))]
pub fn stack_key_prefix(storage_name: &str) -> String {
	format!("{storage_name}:")
}

/// `key` without its [`stack_key_prefix`], if it has one.
#[cfg(not(target_arch = "wasm32"))]
pub fn without_stack_key_prefix(key: &str) -> &str {
	key.strip_prefix(STORAGE_NAME_START)
		.and_then(|named| named.split_once(':'))
		.map_or(key, |(_, key)| key)
}
