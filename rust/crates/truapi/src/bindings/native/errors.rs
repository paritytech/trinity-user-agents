use crate::{KeepMaterialError, latest::MaterialFailure};

/// Why the core database status could not be read.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativeCoreDatabaseError {
	/// The database could not be read.
	#[error("core database unavailable: {reason}")]
	Unavailable {
		/// What failed.
		reason: String,
	},
}

impl From<crate::store::DbError> for NativeCoreDatabaseError {
	fn from(error: crate::store::DbError) -> Self {
		Self::Unavailable { reason: error.to_string() }
	}
}

/// Why a material was not kept, value-shaped for UniFFI.
///
/// [`KeepMaterialError`] carries the [`crate::store::DbError`] that stopped the
/// save, which wraps a SQLite error with no UniFFI representation, so the
/// database failure travels as its message.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativeKeepMaterialError {
	/// The core cannot read the material, or the host draws no materials.
	#[error("refused: {reason:?}")]
	Refused {
		/// Why the material was refused.
		reason: MaterialFailure,
	},
	/// The core database did not save it.
	#[error("not saved: {reason}")]
	NotSaved {
		/// What failed.
		reason: String,
	},
}

impl From<KeepMaterialError> for NativeKeepMaterialError {
	fn from(error: KeepMaterialError) -> Self {
		match error {
			KeepMaterialError::Refused(reason) => Self::Refused { reason },
			KeepMaterialError::NotSaved(error) => Self::NotSaved { reason: error.to_string() },
		}
	}
}
