use alloc::string::String;
use parity_scale_codec::{Decode, Encode};

use crate::product_id::ProductId;

/// What an Honour vote is about. The host shows it on the sheet.
///
/// The host reads each dotNS name under the stack's TLD, as it reads every
/// product name a product writes: on a `paseo` stack `chess.dot` is
/// `chess.paseo`, and a name under another TLD is not a subject. The subject
/// id on chain is the `blake2_256` of `"honour/subject/dotns:" ++ name`,
/// `"honour/subject/tag:" ++ tag` or `"honour/subject/item:" ++ scope ++ "/"
/// ++ id`, with each name as the host reads it.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum HonourSubject {
	/// A product or a person, by their dotNS name, such as `chess.dot` or
	/// `alice.dot`. A development `localhost` id is not a subject.
	DotNs(ProductId),
	/// A word anyone can vote on, shared by every product, such as `rust`: 1
	/// to 128 bytes of `a-z`, `0-9`, `-` and `_`.
	Tag(String),
	/// Something that belongs to `scope`, by the scope's own `id`, such as item
	/// `item-8f3a` of `market.dot`.
	Item {
		/// The dotNS name the item belongs to, a product's or a person's. A
		/// development `localhost` id is not a scope.
		scope: ProductId,
		/// The item's id within `scope`: 1 to 128 bytes of `a-z`, `0-9`, `-`,
		/// `.`, `_` and `/`.
		id: String,
	},
}

/// Which way a vote moves a subject's score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum HonourDirection {
	/// Adds one to the score.
	Up,
	/// Takes one from the score.
	Down,
}

/// Request to cast the user's vote on a subject.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostHonourVoteRequest {
	/// The subject to vote on.
	pub subject: HonourSubject,
	/// The direction of the vote.
	pub direction: HonourDirection,
}

/// Error from [`crate::api::Honour::vote`].
///
/// The errors that depend on the user's votes or personhood come only after
/// a notice sheet that states them, so a product cannot probe the user's
/// votes with them. `InvalidSubject` and `InProgress` for this product's own
/// vote or clear come without a sheet, `Unreachable` with or without one, and
/// `Declined` without one when the host cannot show a sheet.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostHonourVoteError {
	/// The subject breaks a rule of [`HonourSubject`].
	InvalidSubject,
	/// A vote or clear on the subject, or on the point it needs, has no final
	/// status yet. Without a sheet when it is this product's; after one when
	/// it is another product's or another call's.
	InProgress,
	/// The user declined.
	Declined,
	/// The user has a vote on the subject in this direction. On a People
	/// runtime without `clear`, also a vote in the other direction.
	AlreadyVoted,
	/// The user's vote on the subject is in the other direction, and its
	/// point is frozen until `available_at`.
	ChangeTooSoon {
		/// When the point can move, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// Every point is frozen or used by a vote in progress.
	NoPointAvailable {
		/// When the first point is free, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// The user is not a full person.
	NotEligible,
	/// The host cannot read the People chain, or cannot register the vote
	/// within 2 minutes of the user's confirmation.
	Unreachable,
}

/// Request to withdraw the user's vote on a subject.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostHonourClearRequest {
	/// The subject whose vote to withdraw.
	pub subject: HonourSubject,
}

/// Error from [`crate::api::Honour::clear`].
///
/// The errors that depend on the user's votes or personhood come only after
/// a notice sheet that states them. `InvalidSubject` and `InProgress` for
/// this product's own vote or clear come without a sheet, `Unreachable` with
/// or without one, and `Declined` without one when the host cannot show a
/// sheet.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostHonourClearError {
	/// The subject breaks a rule of [`HonourSubject`].
	InvalidSubject,
	/// A vote or clear on the subject, or on the point of its vote,
	/// has no final status yet. Without a sheet when it is this product's;
	/// after one when it is another product's or another call's.
	InProgress,
	/// The user declined.
	Declined,
	/// The user has no vote on the subject.
	NotVoted,
	/// The point with the vote is frozen until `available_at`.
	ClearTooSoon {
		/// When the point can be cleared, in seconds since the Unix epoch.
		available_at: u64,
	},
	/// The user is not a full person.
	NotEligible,
	/// The host cannot read the People chain, or cannot register the clear
	/// within 2 minutes of the user's confirmation.
	Unreachable,
}

/// Request to follow the latest vote or clear on a subject.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostHonourStatusSubscribeRequest {
	/// The subject the vote or clear is on.
	pub subject: HonourSubject,
}

/// What a vote or clear does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(all(feature = "runtime", not(target_arch = "wasm32")), derive(uniffi::Enum))]
pub enum HonourAction {
	/// Casts a vote, or changes its direction.
	Vote(HonourDirection),
	/// Withdraws the vote.
	Clear,
}

/// Why a vote or clear can no longer take effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Encode, Decode)]
pub enum HonourFailure {
	/// No block included it while its call was valid.
	Expired,
	/// The node rejected it, for example because the ring changed.
	Rejected,
	/// A block included it and its dispatch failed.
	DispatchFailed,
}

/// Status of the latest vote or clear by this product on a subject, for the
/// signed-in user, started on the device with the personhood key or on a host
/// paired with it. `None`, `Done` and `Failed` change only with a new
/// vote or clear, so a subscription ends after one of them.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostHonourStatusSubscribeItem {
	/// This product has no vote or clear on the subject.
	None,
	/// Submitted and not in a block.
	Pending {
		/// What it does.
		action: HonourAction,
	},
	/// In a block that is not finalized. A reorg moves it back to `Pending`.
	InBlock {
		/// What it does.
		action: HonourAction,
		/// Hash of the block. A product reads the subject's score at this block.
		block_hash: [u8; 32],
		/// Number of the block.
		block_number: u64,
	},
	/// In a finalized block.
	Done {
		/// What it does.
		action: HonourAction,
	},
	/// It can no longer take effect.
	Failed {
		/// What it does.
		action: HonourAction,
		/// Why it failed.
		reason: HonourFailure,
	},
}

/// Error from [`crate::api::Honour::status_subscribe`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum HostHonourStatusSubscribeError {
	/// The subject breaks a rule of [`HonourSubject`].
	InvalidSubject,
}
