//! The name a host keeps a stack's data apart under.

use sha2::{Digest, Sha256};

/// A directory-safe name for the stack with `stack_id`, as
/// `trinity_stack::Pointer::stack_id` gives it: `stack-` and the first 32 hex
/// digits of the SHA-256 of the id.
///
/// A host keeps each imported stack's core storage, product storage,
/// encrypted store and core database under it, and the bundled stack's where
/// they have always been.
pub fn stack_storage_name(stack_id: &str) -> String {
	let digest = Sha256::digest(stack_id.as_bytes());
	format!("stack-{}", hex::encode(&digest[..16]))
}
