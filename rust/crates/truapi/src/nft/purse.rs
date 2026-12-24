//! Purse records.

use parity_scale_codec::{Decode, Encode};

use super::ledger::SessionEnded;
use crate::{installation::InstallationNotActive, store::DbError};

/// A purse's id. Ids are allocated in order from 0 and never reused, because
/// each one becomes part of its items' key derivation and recovery walks them
/// in order.
#[derive(
	Clone,
	Copy,
	Debug,
	PartialEq,
	Eq,
	Hash,
	PartialOrd,
	Ord,
	Encode,
	Decode,
	derive_more::Display,
	derive_more::From,
)]
pub struct PurseId(pub u32);

uniffi::custom_type!(PurseId, u32, {
	lower: |id| id.0,
	try_lift: |id| Ok(PurseId(id)),
});

/// No purse has this id.
#[derive(Clone, Debug, thiserror::Error)]
#[error("purse {} does not exist", .0.0)]
pub struct UnknownPurse(pub PurseId);

impl PurseId {
	/// The purse every user has. No product owns it.
	pub const MAIN: Self = Self(u32::MAX);
}

/// Bytes the caller attaches to a purse when it creates it, written in the
/// same transaction. A tag lets the layer above group purses and attach its
/// own metadata to them; ownership is one such use, with the owner in the
/// tag. Layer 1 stores and matches tags but never reads their contents. The
/// empty tag marks a purse no caller has claimed: the main purse, and purses
/// recovered without metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PurseTag(pub Vec<u8>);

uniffi::custom_type!(PurseTag, Vec<u8>, {
	lower: |tag| tag.0,
	try_lift: |bytes| Ok(PurseTag(bytes)),
});

/// A stored purse.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PurseRecord {
	/// Its id.
	pub id: PurseId,
	/// The name it was created with.
	pub name: String,
	/// The tag it was created with.
	pub tag: PurseTag,
}

/// Why a purse could not be created.
#[derive(Debug, thiserror::Error)]
pub enum CreatePurseError {
	/// Every id below [`PurseId::MAIN`] is taken.
	#[error("no purse id left: ids 0..{} are all taken", u32::MAX)]
	IdsExhausted,
	/// The session ended while the call waited for the purses to be ready.
	#[error(transparent)]
	SessionEnded(#[from] SessionEnded),
	/// This installation stopped being the active one before the write.
	#[error(transparent)]
	NotActive(#[from] InstallationNotActive),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}
