//! What one round of reads at a block found, by kind of asset.

use std::collections::HashMap;

use super::Asset;
use crate::{
	chain::HashAndNumber,
	coinage::{Exponent, policy::RingOccupancy},
	platform::StackRun,
};

/// What the chain showed, all at one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockReads {
	/// The best block every read was made at.
	pub at: HashAndNumber,
	/// The number of the finalized block at the time of the reads.
	pub finalized: u64,
	/// The run of the stack's chains that both blocks belong to.
	pub run: StackRun,
	/// What the account of each coin holds. A peer's coin is a coin too.
	pub coins: HashMap<Asset, Result<CoinRead, ReadFailed>>,
	/// Where the key of each entry stands.
	pub entries: HashMap<Asset, Result<EntryRead, ReadFailed>>,
}

/// The read did not return. Whoever made the read logs the reason.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[display("the read did not return")]
pub struct ReadFailed;

/// What a coin's account holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoinRead {
	/// No coin.
	Absent,
	/// The coin.
	Present(CoinOnChain),
	/// A coin of another coinage instance, which this layer cannot use.
	OtherInstance,
}

/// Where an entry's key stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryRead {
	/// It is no member.
	Absent,
	/// It waits to be put into a ring.
	Onboarding,
	/// It is suspended from its ring.
	Suspended,
	/// It is in a ring, and the chain marks its alias as unloaded.
	Unloaded(EntryOnChain),
	/// It is in a ring, and its alias is not unloaded.
	Included(EntryOnChain),
}

impl CoinRead {
	/// The coin, when there is one that this layer can use.
	pub fn coin_on_chain(&self) -> Option<&CoinOnChain> {
		match self {
			Self::Present(coin) => Some(coin),
			Self::Absent | Self::OtherInstance => None,
		}
	}
}

impl EntryRead {
	/// The entry in its ring, unloaded or not.
	pub fn entry_in_ring(&self) -> Option<&EntryOnChain> {
		match self {
			Self::Unloaded(entry) | Self::Included(entry) => Some(entry),
			Self::Absent | Self::Onboarding | Self::Suspended => None,
		}
	}

	/// Whether this is an entry whose key its ring's root includes.
	pub fn shows_included_key(&self, page_size: u32) -> bool {
		matches!(self, Self::Included(entry) if entry.key_included(page_size))
	}
}

/// A coin as the chain shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoinOnChain {
	/// Its exponent.
	pub exponent: Exponent,
	/// Its age.
	pub age: u32,
	/// When its lock after a failed dispatch ends, in Unix seconds.
	pub locked_until: Option<u64>,
}

/// An entry in its ring, as the chain shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryOnChain {
	/// The ring's index.
	pub ring: u32,
	/// The ring's current revision.
	pub revision: u32,
	/// The page of the ring the entry's key is on.
	pub page: u32,
	/// The key's position within that page.
	pub position: u32,
	/// How many members the ring has.
	pub members: u32,
	/// How many members the ring's root includes.
	pub included: u32,
	/// Whether the ring accepts no more members.
	pub closed: bool,
	/// When the ring expires, in Unix seconds, once it is closed.
	pub expires_at: Option<u64>,
	/// When the entry's alias lock ends, in Unix seconds.
	pub locked_until: Option<u64>,
	/// How many aliases an unload has marked in the ring; none when the
	/// runtime keeps no such count, or the read failed.
	pub unloaded: Option<u32>,
}

/// A ring at one revision of its root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RingRevision {
	/// The ring's index.
	pub ring: u32,
	/// The revision.
	pub revision: u32,
}

impl EntryOnChain {
	/// The ring and its revision. Entries of one denomination that share both
	/// can be unloaded together, because their proofs verify against one root.
	pub fn ring_revision(&self) -> RingRevision {
		RingRevision { ring: self.ring, revision: self.revision }
	}

	/// How full its ring is, when a full ring has `size` members.
	pub fn occupancy(&self, size: u32) -> RingOccupancy {
		RingOccupancy { size, included: self.included, unloaded: self.unloaded }
	}

	/// Whether the ring's root includes the entry's key: the included count
	/// passes the key's index in the whole ring, not just in its page.
	pub fn key_included(&self, page_size: u32) -> bool {
		let index = u64::from(self.page) * u64::from(page_size) + u64::from(self.position);
		u64::from(self.included) > index
	}
}

/// What a read can say about the asset it was made for.
pub trait AssetRead {
	/// Whether the chain shows the asset itself: a coin of this layer's
	/// instance, or an entry's key wherever it stands.
	fn shows_asset(&self) -> bool;
}

impl AssetRead for CoinRead {
	fn shows_asset(&self) -> bool {
		matches!(self, Self::Present(_))
	}
}

impl AssetRead for EntryRead {
	fn shows_asset(&self) -> bool {
		!matches!(self, Self::Absent)
	}
}
