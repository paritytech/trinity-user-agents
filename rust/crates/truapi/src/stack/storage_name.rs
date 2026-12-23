//! The name a host keeps a stack's data apart under.

use sha2::{Digest, Sha256};

/// A directory-safe name for the stack with `stack_id`.
///
/// `stack_id` is what `trinity_stack::Pointer::stack_id` gives. The name is
/// `stack-` and the first 32 hex digits of its SHA-256.
///
/// A host keeps each imported stack's core storage, product storage, encrypted
/// store and core database under it. The bundled stack's data stays where it
/// has always been.
pub fn stack_storage_name(stack_id: &str) -> String {
	let digest = Sha256::digest(stack_id.as_bytes());
	format!("stack-{}", hex::encode(&digest[..16]))
}
