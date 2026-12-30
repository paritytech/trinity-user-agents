//! Device sync progress for one pairing.

use crate::store::DbError;

/// Where the next device sync with a paired host can resume.
///
/// A new pairing starts with both fields unset. Changing one leaves the
/// other intact.
#[derive(Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct DeviceSyncCheckpoint {
	/// End of the last completed outgoing scan, in milliseconds since the Unix epoch.
	pub outgoing_update_time: Option<u64>,
	/// The last offer the device sync engine recorded for this pairing.
	pub last_sync_offer_id: Option<String>,
}

/// Why device sync progress could not be read or recorded.
#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum DeviceSyncError {
	/// The pairing does not belong to the active wallet, or no wallet is active.
	#[error("the pairing is not active")]
	NotPaired,
	/// The core database could not read or update the checkpoint.
	#[error("device sync storage failed: {reason}")]
	Storage {
		/// What went wrong, for a log.
		reason: String,
	},
}

impl From<DbError> for DeviceSyncError {
	fn from(error: DbError) -> Self {
		Self::Storage { reason: error.to_string() }
	}
}
