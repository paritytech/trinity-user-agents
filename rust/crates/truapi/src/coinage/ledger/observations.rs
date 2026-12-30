//! What the chain last showed for each coin and each entry, and how a new read
//! changes it.
//!
//! An asset has an [`Observation`] from the first read that returned for it.
//! An asset without one was never observed, which is not the same as absent.

mod rows;

pub use rows::{all_coin_observations, all_entry_observations};

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, Transaction};

use self::rows::{
	read_coin_observation, read_entry_observation, write_coin_observation, write_entry_observation,
};
use super::{
	Asset,
	chain_reads::{AssetRead, BlockReads, CoinRead, EntryRead, ReadFailed},
	settings::{read_setting, write_setting},
};
use crate::{platform::StackRun, store::DbError};

/// The setting that holds the [`FinalizedBlock`] with the highest number seen.
const HIGHEST_FINALIZED: &str = "highest_finalized";

/// Whether the stored value is what the last read returned.
///
/// The core database stores the name of the variant, so a variant must not be
/// renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum Observed {
	/// The last read returned the stored value.
	UpToDate,
	/// Reads have failed since the stored value was read.
	Stale,
}

/// What the ledger stores about an asset's chain state, once a read of it has
/// returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation<Read> {
	/// The last value the chain showed.
	pub value: Read,
	/// Whether reads have failed since.
	pub observed: Observed,
	/// The best block that first showed the asset; none while no block did.
	pub first_seen: Option<FirstSeen>,
}

/// What the ledger stores about an entry's chain state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryObservation {
	/// Where the entry's key stands.
	pub observation: Observation<EntryRead>,
	/// When the entry's key was first seen included in the root of the ring it is
	/// in now, in Unix seconds. It starts again in another ring, as in the Android
	/// app, because the entry has not been mixed with the members of that ring.
	pub included_at: Option<u64>,
}

/// The best block that first showed an asset. A reorganisation can drop that
/// block later, and the record stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FirstSeen {
	/// The block's number.
	pub block: u64,
	/// When it was read, in Unix seconds.
	pub at: u64,
}

/// A finalized block's number, and the run of the stack's chains it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct FinalizedBlock {
	/// The run.
	pub run: StackRun,
	/// The number.
	pub number: u64,
}

impl FinalizedBlock {
	/// Whether a node that shows `newest` as its newest block of `run` is behind this block. The
	/// node still syncs then, and nothing that it shows as absent is evidence.
	///
	/// It says nothing about another run than its own. After a wipe a chain starts again at
	/// block zero, and its reads would count as failed until it passes the old height.
	pub fn is_ahead_of(&self, newest: u64, run: &StackRun) -> bool {
		self.run == *run && newest < self.number
	}
}

/// How [`record_observations`] took the reads of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordedReads {
	/// As what the chain shows.
	AsShown,
	/// As failed, because the node that answered is behind. They prove nothing.
	AsFailed,
}

/// Stores what `reads` found at its best block, for each asset whose
/// observation changes.
///
/// The last value read replaces the stored one, also when its block is lower,
/// because a reorganisation can lead to a shorter chain. A read that failed
/// leaves the stored value and marks it as stale. All reads count as failed
/// when their block is below the highest finalized block seen so far. No
/// reorganisation goes below that one, so the node that answered is behind.
pub fn record_observations(
	tx: &Transaction<'_>,
	reads: &BlockReads,
	now: u64,
	page_size: u32,
) -> Result<RecordedReads, DbError> {
	let stored_highest = highest_finalized_block(tx)?
		.filter(|stored| stored.run == reads.run)
		.map(|stored| stored.number);
	let highest_finalized =
		stored_highest.map_or(reads.finalized, |stored| stored.max(reads.finalized));
	if stored_highest != Some(highest_finalized) {
		let raised = FinalizedBlock { run: reads.run.clone(), number: highest_finalized };
		write_setting(tx, HIGHEST_FINALIZED, &raised)?;
	}
	let is_node_behind = reads.at.number < highest_finalized;
	let node = if is_node_behind { Err(ReadFailed) } else { Ok(()) };
	let at = FirstSeen { block: reads.at.number, at: now };
	for (coin, read) in &reads.coins {
		record_coin_read(tx, coin, node.and(*read), at)?;
	}
	for (entry, read) in &reads.entries {
		record_entry_read(tx, entry, node.and(*read), at, page_size)?;
	}
	Ok(if is_node_behind { RecordedReads::AsFailed } else { RecordedReads::AsShown })
}

/// The highest finalized block seen so far.
pub fn highest_finalized_block(conn: &Connection) -> Result<Option<FinalizedBlock>, DbError> {
	read_setting(conn, HIGHEST_FINALIZED)
}

/// Stores the observation of `coin` after `read` was made at `at`, if it
/// differs from the stored one.
pub fn record_coin_read(
	tx: &Transaction<'_>,
	coin: &Asset,
	read: Result<CoinRead, ReadFailed>,
	at: FirstSeen,
) -> Result<(), DbError> {
	let stored = read_coin_observation(tx, coin)?;
	let current = apply_read(stored, read, at);
	match current.filter(|_| current != stored) {
		Some(changed) => write_coin_observation(tx, coin, &changed),
		None => Ok(()),
	}
}

/// Stores the observation of `entry` after `read` was made at `at`, if it
/// differs from the stored one.
pub fn record_entry_read(
	tx: &Transaction<'_>,
	entry: &Asset,
	read: Result<EntryRead, ReadFailed>,
	at: FirstSeen,
	page_size: u32,
) -> Result<(), DbError> {
	let stored = read_entry_observation(tx, entry)?;
	let current = apply_entry_read(stored, read, at, page_size);
	match current.filter(|_| current != stored) {
		Some(changed) => write_entry_observation(tx, entry, &changed),
		None => Ok(()),
	}
}

/// The observation that follows `stored` once `read` was made at `at`. None as
/// long as no read has returned.
fn apply_read<Read: AssetRead>(
	stored: Option<Observation<Read>>,
	read: Result<Read, ReadFailed>,
	at: FirstSeen,
) -> Option<Observation<Read>> {
	let Ok(value) = read else {
		return stored.map(|stored| Observation { observed: Observed::Stale, ..stored });
	};
	let first_seen = stored.and_then(|stored| stored.first_seen);
	let first_seen = first_seen.or(value.shows_asset().then_some(at));
	Some(Observation { value, observed: Observed::UpToDate, first_seen })
}

/// The same for an entry, which also keeps when its key was first included.
fn apply_entry_read(
	stored: Option<EntryObservation>,
	read: Result<EntryRead, ReadFailed>,
	at: FirstSeen,
	page_size: u32,
) -> Option<EntryObservation> {
	let shows_included_key = read.is_ok_and(|entry| entry.shows_included_key(page_size));
	let observation = apply_read(stored.map(|stored| stored.observation), read, at)?;
	let kept_included_at = stored
		.filter(|stored| ring_index(&stored.observation.value) == ring_index(&observation.value))
		.and_then(|stored| stored.included_at);
	let included_at = kept_included_at.or(shows_included_key.then_some(at.at));
	Some(EntryObservation { observation, included_at })
}

/// The index of the ring that `entry` is in, if it is in one.
fn ring_index(entry: &EntryRead) -> Option<u32> {
	entry.entry_in_ring().map(|entry| entry.ring)
}
