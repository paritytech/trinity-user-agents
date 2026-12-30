//! The statement slots a host gives its paired hosts.

use crate::platform::PairedSsoPeer;

/// The statement slots a host gives its paired hosts.
///
/// A paired host posts its requests under one. The slot belongs to its
/// statement account: a host that pairs on that account under another
/// encryption key keeps it, and no release is asked for the old key.
#[async_trait::async_trait]
pub trait PairedHostSlots: Send + Sync {
	/// Give `peer` a statement slot.
	///
	/// Called for every pairing the user approves, also of a host that is
	/// already paired, so allocating twice leaves `peer` one slot. The core
	/// waits for the answer without a limit, and the pairings that follow
	/// wait with it.
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError>;

	/// Take back the slot of `peer`, which is no longer paired.
	async fn release(&self, peer: PairedSsoPeer);
}

/// Why a paired host got no statement slot.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
#[must_use]
pub enum PairedHostSlotError {
	/// Every slot is taken. Removing a paired host frees one.
	#[error("no statement slot is free")]
	NoFreeSlot,
	/// The allocation failed for another reason.
	#[error("{reason}")]
	Failed {
		/// What went wrong, for a log.
		reason: String,
	},
}
