//! Errors shared by the database and native readers.

use std::io;

use truapi::latest::GenericError;

use super::ChatStoreError;
use crate::store::DbError;

/// Failure of the task or route serving a chat operation.
///
/// Native callers receive `NotConfigured` for an expired route and
/// `Database` for a task failure, with the failure reason.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum OperationError {
	/// The host could not start its shared executor.
	#[error(transparent)]
	Executor(io::Error),
	/// The writer stopped before handing back its result.
	#[error("the chat write ended without a result")]
	WriteInterrupted,
	/// The runtime that submitted the operation no longer owns the store.
	#[error("chat store owner changed")]
	OwnerChanged,
	/// The original signed-in session is no longer active.
	#[error("chat session ended")]
	SessionEnded,
	/// The original declaration or open screen can no longer take the action.
	#[error("chat room route expired")]
	RouteExpired,
}

impl From<OperationError> for ChatStoreError {
	fn from(error: OperationError) -> Self {
		match error {
			OperationError::Executor(_) | OperationError::WriteInterrupted => {
				Self::Database { reason: error.to_string() }
			},
			OperationError::OwnerChanged |
			OperationError::SessionEnded |
			OperationError::RouteExpired => Self::NotConfigured,
		}
	}
}

impl From<DbError> for ChatStoreError {
	fn from(error: DbError) -> Self {
		Self::Database { reason: error.to_string() }
	}
}

impl From<rusqlite::Error> for ChatStoreError {
	fn from(error: rusqlite::Error) -> Self {
		Self::Database { reason: error.to_string() }
	}
}

impl From<async_sqlite::Error> for ChatStoreError {
	fn from(error: async_sqlite::Error) -> Self {
		Self::Database { reason: error.to_string() }
	}
}

/// Convert a store failure at the platform boundary.
pub fn store_error(error: ChatStoreError) -> GenericError {
	GenericError { reason: error.to_string() }
}
