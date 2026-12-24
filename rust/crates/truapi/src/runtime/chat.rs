//! Connection-scoped Chat streams shared by product and native entrypoints.

use crate::host_core::ProductRuntimeError;

/// Chat access policy shared by the wire runtime and the native entrypoints.
///
/// Returns `capability`, which is what the host installed for Chat. Fails with
/// `Denied` for an execution that is not a worker or has no active session, and
/// with `Unsupported` when the host installed nothing.
pub fn chat_access_for<T>(
	execution_kind: crate::platform::ExecutableKind,
	has_session: bool,
	capability: Option<T>,
) -> Result<T, ProductRuntimeError> {
	if execution_kind != crate::platform::ExecutableKind::Worker || !has_session {
		return Err(ProductRuntimeError::Denied);
	}
	capability.ok_or(ProductRuntimeError::Unsupported)
}
