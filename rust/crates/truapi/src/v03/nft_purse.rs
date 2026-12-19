use alloc::vec::Vec;
use parity_scale_codec::{Decode, Encode};

use crate::v01::{NftPurseClearedItem, NftPurseClearingReference, NftPurseItemKey};

/// Progress of an operation that moves items.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum NftPurseStatus {
	/// Neither an optimistic success nor a terminal failure is observed yet.
	InProgress,
	/// At least one item is not yet cleared in a finalized block.
	Clearing {
		/// Items cleared so far.
		cleared: Vec<NftPurseClearedItem>,
	},
	/// Terminal: every item is cleared in a finalized block.
	Cleared {
		/// Every item, each finalized.
		cleared: Vec<NftPurseClearedItem>,
		/// Reference for reconciliation and receipts.
		reference: NftPurseClearingReference,
	},
	/// Terminal: every transaction settled and some of them failed.
	Incomplete {
		/// Items that cleared.
		cleared: Vec<NftPurseClearedItem>,
		/// Items that failed, each with why.
		failed: Vec<NftPurseFailedItem>,
		/// Reference for the cleared part.
		reference: NftPurseClearingReference,
	},
}

/// One item an operation could not move.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct NftPurseFailedItem {
	/// Source key, from the origin purse or from the cheque.
	pub key: NftPurseItemKey,
	/// Why the item could not be moved.
	pub reason: NftPurseFailureReason,
}

/// Why an operation could not move an item.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum NftPurseFailureReason {
	/// Someone else moved the item first, such as the sender revoking a
	/// cheque before its deposit, or the recipient depositing it before the
	/// revoke.
	MovedByOtherParty,
	/// The wait limit passed while the item had not reached its source key,
	/// its source key was locked, or the host could not sign its move.
	TimedOut,
	/// The move needed a PGAS claim to pay its fee, and the claim failed.
	Unfunded,
	/// The move had to be fee-less, and the item has no fee-less move left.
	MovesExhausted,
	/// Any other cause.
	Other,
}
