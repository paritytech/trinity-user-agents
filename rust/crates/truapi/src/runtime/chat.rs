//! Connection-scoped Chat streams shared by product and native entrypoints.

use std::sync::Arc;

use crate::host_core::ProductRuntimeError;

/// Chat access policy shared by the wire runtime and the native entrypoints:
/// only a Chat-kind execution with an active session may use Chat, and the
/// host must have installed a native adapter.
pub fn chat_platform_for(
	execution_kind: crate::platform::ExecutableKind,
	has_session: bool,
	chat: Option<&Arc<dyn crate::platform::ChatPlatform>>,
) -> Result<Arc<dyn crate::platform::ChatPlatform>, ProductRuntimeError> {
	chat_access_for(execution_kind, has_session, chat.cloned())
}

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
