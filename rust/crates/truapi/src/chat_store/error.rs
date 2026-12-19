//! Errors shared by the database and native readers.

use std::io;

use truapi::latest::GenericError;

use super::ChatStoreError;
use crate::store::DbError;

/// Failure of the task serving a chat operation.
///
/// Native callers receive `Database` with the failure reason.
#[derive(Debug, thiserror::Error)]
#[must_use]
pub enum OperationError {
	/// The host could not start its shared executor.
	#[error(transparent)]
	Executor(io::Error),
}

impl From<OperationError> for ChatStoreError {
	fn from(error: OperationError) -> Self {
		match error {
			OperationError::Executor(_) => Self::Database { reason: error.to_string() },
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
