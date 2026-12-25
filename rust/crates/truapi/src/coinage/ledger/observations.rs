//! What the chain last showed for each asset and each unload token, and how a
//! new read changes it (B2 `record_observations`).

use std::collections::HashMap;

use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Transaction, named_params};

use super::{
	Asset,
	settings::{read_setting, write_setting},
};
use crate::{
	chain::HashAndNumber,
	coinage::{
		Exponent,
		queries::{decode, decode_optional, rows},
	},
	platform::StackRun,
	runtime::personhood::PersonhoodCollection,
	store::DbError,
};

/// The setting that holds the [`ObservedHeads`].
const OBSERVED_HEADS: &str = "observed_heads";

/// One unload-token identity: a slot of the allowance that a personhood
/// collection has in a period (D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
pub struct TokenId {
	/// The collection whose key signs for the token.
	pub collection: PersonhoodCollection,
	/// The period.
	pub period: u32,
	/// The slot, that is the counter value, within the period.
	pub slot: u32,
}

/// The free unload tokens that a personhood collection gives its members in
/// one period (D1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct UnloadAllowance {
	/// The collection the user is a member of.
	pub collection: PersonhoodCollection,
	/// How many tokens a period has.
	pub tokens: u32,
}

/// A block: its number and hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode, uniffi::Record)]
pub struct BlockRef {
	/// The block's number.
	pub number: u32,
	/// The block's hash.
	pub hash: [u8; 32],
}

impl From<HashAndNumber> for BlockRef {
	/// A number above the 32 bits of the runtime's block numbers becomes the highest.
	fn from(block: HashAndNumber) -> Self {
		Self { number: u32::try_from(block.number).unwrap_or(u32::MAX), hash: block.hash.0 }
	}
}

/// What F1 read, all at one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockReads {
	/// The best block every read was made at.
	pub at: BlockRef,
	/// The number of the finalized block at the time of the reads.
	pub finalized: u32,
	/// The run of the stack's chains that both blocks belong to.
	pub run: StackRun,
	/// The reads.
	pub reads: Vec<(Subject, ReadOutcome)>,
}

/// What a read is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Encode, Decode)]
pub enum Subject {
	/// A coin or an entry.
	Asset(Asset),
	/// An unload-token identity.
	Token(TokenId),
	/// The free unload tokens the user's collection may spend in one period.
	UnloadAllowance,
}

/// The outcome of one read.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub enum ReadOutcome {
	/// The read did not return (invariant 6).
	Failed,
	/// A coin's account.
	Coin(CoinRead),
	/// An entry's key among the recycler's members.
	Entry(EntryRead),
	/// Whether the chain records the token as consumed.
	Token {
		/// It does.
		consumed: bool,
	},
	/// The free unload tokens of one period.
	UnloadAllowance(UnloadAllowance),
}

impl ReadOutcome {
	/// Whether the chain shows the asset itself: a coin of this layer's
	/// instance, or an entry's key wherever it stands.
	fn shows_asset(&self) -> bool {
		match self {
			Self::Coin(coin) => matches!(coin, CoinRead::Present(_)),
			Self::Entry(entry) => !matches!(entry, EntryRead::Absent),
			Self::Failed | Self::Token { .. } | Self::UnloadAllowance(_) => false,
		}
	}

	/// Whether this is an entry whose key its ring's root includes.
	fn shows_included_key(&self, page_size: u32) -> bool {
		matches!(self, Self::Entry(EntryRead::Included(entry)) if entry.key_included(page_size))
	}

	/// The entry in a ring that this shows, unloaded or not.
	fn entry_in_ring(&self) -> Option<&EntryOnChain> {
		match self {
			Self::Entry(EntryRead::Included(entry) | EntryRead::Unloaded(entry)) => Some(entry),
			_ => None,
		}
	}
}

/// What a coin's account holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum CoinRead {
	/// No coin.
	Absent,
	/// The coin.
	Present(CoinOnChain),
	/// A coin of another coinage instance, which this layer cannot use.
	OtherInstance,
}

/// Where an entry's key stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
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

/// A coin as the chain shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct CoinOnChain {
	/// Its exponent.
	pub exponent: Exponent,
	/// Its age.
	pub age: u32,
	/// When its lock after a failed dispatch ends, in Unix seconds.
	pub locked_until: Option<u64>,
}

/// An entry in its ring, as the chain shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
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

	/// Whether the ring's root includes the entry's key: the included count
	/// passes the key's index in the whole ring, not just in its page
	/// (B1 invariant 4).
	pub fn key_included(&self, page_size: u32) -> bool {
		let index = u64::from(self.page) * u64::from(page_size) + u64::from(self.position);
		u64::from(self.included) > index
	}
}

/// Whether the chain has reported on a subject: B1's third axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum Observed {
	/// It never has.
	Never,
	/// It last reported at this block.
	At(BlockRef),
	/// Reads have failed since it last reported, at this block.
	FailedSince(BlockRef),
}

/// What the ledger stores about a subject's chain state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
	/// Whether, and when, the chain reported.
	pub observed: Observed,
	/// The last value the chain reported; never a failed read.
	pub value: Option<ReadOutcome>,
	/// For an entry, when its key was first seen included in the root of the
	/// ring it is in now, in Unix seconds. It starts again in another ring, as
	/// in the shipped Android wallet.
	pub included_at: Option<u64>,
	/// The best block that first showed the asset; none for a token or the
	/// allowance.
	pub first_seen: Option<FirstSeen>,
}

/// The best block that first showed an asset. A reorganisation can drop that
/// block later, and the record stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct FirstSeen {
	/// The block's number.
	pub block: u32,
	/// When it was read, in Unix seconds.
	pub at: u64,
}

impl Observation {
	/// The observation of a subject the chain has not reported on.
	fn unobserved() -> Self {
		Self { observed: Observed::Never, value: None, included_at: None, first_seen: None }
	}

	/// Whether the last value read shows the asset itself: a coin of this
	/// layer's instance, or an entry's key wherever it stands.
	pub fn shows_asset(&self) -> bool {
		self.value.as_ref().is_some_and(ReadOutcome::shows_asset)
	}

	/// The coin that the last value read shows.
	pub fn coin_on_chain(&self) -> Option<&CoinOnChain> {
		match self.value.as_ref()? {
			ReadOutcome::Coin(CoinRead::Present(coin)) => Some(coin),
			_ => None,
		}
	}

	/// The entry in a ring that the last value read shows, unloaded or not.
	pub fn entry_in_ring(&self) -> Option<&EntryOnChain> {
		self.value.as_ref()?.entry_in_ring()
	}

	/// Whether the last value read shows an entry whose alias the chain marks
	/// as unloaded.
	pub fn shows_unloaded_entry(&self) -> bool {
		matches!(self.value, Some(ReadOutcome::Entry(EntryRead::Unloaded(_))))
	}

	/// This observation after `read` was made at `block`.
	fn with_read(self, read: &ReadOutcome, block: BlockRef, now: u64, page_size: u32) -> Self {
		if *read == ReadOutcome::Failed {
			return self.with_failed_read();
		}
		Self {
			observed: Observed::At(block),
			value: Some(read.clone()),
			included_at: self
				.kept_inclusion_instant(read)
				.or(read.shows_included_key(page_size).then_some(now)),
			first_seen: self
				.first_seen
				.or(read.shows_asset().then_some(FirstSeen { block: block.number, at: now })),
		}
	}

	/// The inclusion instant that still holds after `read`: none once the entry
	/// left the ring that the stored value shows.
	fn kept_inclusion_instant(&self, read: &ReadOutcome) -> Option<u64> {
		let stored_ring = self.entry_in_ring().map(|entry| entry.ring);
		let ring = read.entry_in_ring().map(|entry| entry.ring);
		self.included_at.filter(|_| stored_ring == ring)
	}

	/// This observation after a read failed. The stored value stays.
	fn with_failed_read(self) -> Self {
		let observed = match self.observed {
			Observed::Never => Observed::Never,
			Observed::At(block) | Observed::FailedSince(block) => Observed::FailedSince(block),
		};
		Self { observed, ..self }
	}
}

/// What F1 has seen of the heads in one run of the stack's chains.
#[derive(Encode, Decode)]
struct ObservedHeads {
	run: StackRun,
	/// The number of the first best block observed.
	first_best: u32,
	/// The clock at the first observation, in Unix seconds.
	first_observed_at: u64,
	/// The highest finalized number seen.
	highest_finalized: u32,
}

/// Stores what F1 read at `reads.at`, a best block.
///
/// The last value read replaces the stored one, also when its block is lower,
/// because a reorganisation can lead to a shorter chain. A read that failed
/// leaves the stored value and marks the subject *read failed since* its
/// block. All reads count as failed when their block is below the highest
/// finalized block seen so far. No reorganisation goes below that one, so the
/// node that answered is behind (invariant 6).
pub fn record_observations(
	tx: &Transaction<'_>,
	reads: &BlockReads,
	now: u64,
	page_size: u32,
) -> Result<(), DbError> {
	let highest_finalized = record_heads(tx, reads, now)?;
	let is_node_behind = is_node_behind(u64::from(reads.at.number), highest_finalized);
	for (subject, read) in &reads.reads {
		let stored = read_observation(tx, subject)?;
		let observation = if is_node_behind {
			stored.with_failed_read()
		} else {
			stored.with_read(read, reads.at, now, page_size)
		};
		write_observation(tx, subject, &observation)?;
	}
	Ok(())
}

/// Stores the heads of `reads` and returns the highest finalized block seen so far.
///
/// Blocks of another run do not count. After a wipe a chain starts again at
/// block zero, and its reads would count as failed until it passes the old
/// height.
fn record_heads(tx: &Transaction<'_>, reads: &BlockReads, now: u64) -> Result<u32, DbError> {
	let stored = read_heads(tx, &reads.run)?;
	let first_best = stored.as_ref().map_or(reads.at.number, |heads| heads.first_best);
	let first_observed_at = stored.as_ref().map_or(now, |heads| heads.first_observed_at);
	let highest_finalized =
		stored.map_or(reads.finalized, |heads| heads.highest_finalized.max(reads.finalized));
	let run = reads.run.clone();
	let heads = ObservedHeads { run, first_best, first_observed_at, highest_finalized };
	write_setting(tx, OBSERVED_HEADS, &heads)?;
	Ok(highest_finalized)
}

/// The heads that F1 has seen in `run`.
fn read_heads(conn: &Connection, run: &StackRun) -> Result<Option<ObservedHeads>, DbError> {
	let stored: Option<ObservedHeads> = read_setting(conn, OBSERVED_HEADS)?;
	Ok(stored.filter(|heads| heads.run == *run))
}

/// Whether a node with the best block `best` is behind the highest finalized block
/// that the layer has seen. The node still syncs then, and nothing it shows as
/// absent is evidence.
pub fn is_node_behind(best: u64, highest_finalized: u32) -> bool {
	best < u64::from(highest_finalized)
}

/// The highest finalized block of `run` that F1 has seen; zero before the first.
/// See [`is_node_behind`].
pub fn highest_finalized(conn: &Connection, run: &StackRun) -> Result<u32, DbError> {
	Ok(read_heads(conn, run)?.map_or(0, |heads| heads.highest_finalized))
}

/// When F1 first observed `run`, by the clock and in Unix seconds. None before that.
pub fn first_observed_at(conn: &Connection, run: &StackRun) -> Result<Option<u64>, DbError> {
	Ok(read_heads(conn, run)?.map(|heads| heads.first_observed_at))
}

/// How many blocks were finalized after the first best block that F1 observed, in
/// the run of the last observation. None before the first one.
pub fn finalized_since_first_head(conn: &Connection) -> Result<Option<u32>, DbError> {
	let stored: Option<ObservedHeads> = read_setting(conn, OBSERVED_HEADS)?;
	Ok(stored.map(|heads| heads.highest_finalized.saturating_sub(heads.first_best)))
}

/// Stores `read`, made at `block`, as the first observation of `asset`.
pub fn record_first_read(
	tx: &Transaction<'_>,
	asset: Asset,
	read: &ReadOutcome,
	block: BlockRef,
	now: u64,
	page_size: u32,
) -> Result<(), DbError> {
	let observation = Observation::unobserved().with_read(read, block, now, page_size);
	write_observation(tx, &Subject::Asset(asset), &observation)
}

/// Every stored observation.
pub fn all_observations(conn: &Connection) -> Result<HashMap<Subject, Observation>, DbError> {
	let query = r#"
		SELECT subject, observed, value, included_at, first_seen
		FROM coinage_observation
	"#;
	let stored =
		rows(conn, query, |row| Ok((decode::<Subject>(row, 0)?, observation_columns(row, 1)?)))?;
	Ok(stored.into_iter().collect())
}

fn read_observation(conn: &Connection, subject: &Subject) -> Result<Observation, DbError> {
	let stored = conn
		.query_row(
			r#"
				SELECT observed, value, included_at, first_seen
				FROM coinage_observation
				WHERE subject = :subject
			"#,
			named_params! { ":subject": subject.encode() },
			|row| observation_columns(row, 0),
		)
		.optional()?;
	Ok(stored.unwrap_or_else(Observation::unobserved))
}

/// Stores `observation` in place of the one stored for `subject`.
fn write_observation(
	tx: &Transaction<'_>,
	subject: &Subject,
	observation: &Observation,
) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_observation (subject, observed, value, included_at, first_seen)
			VALUES (:subject, :observed, :value, :included_at, :first_seen)
			ON CONFLICT (subject) DO UPDATE
			SET observed = excluded.observed,
				value = excluded.value,
				included_at = excluded.included_at,
				first_seen = excluded.first_seen
		"#,
		named_params! {
			":subject": subject.encode(),
			":observed": observation.observed.encode(),
			":value": observation.value.as_ref().map(Encode::encode),
			":included_at": observation.included_at.map(|at| at as i64),
			":first_seen": observation.first_seen.map(|first| first.encode()),
		},
	)?;
	Ok(())
}

/// The observation in the columns `observed, value, included_at, first_seen`
/// of `row`, starting at `first`.
fn observation_columns(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Observation> {
	Ok(Observation {
		observed: decode(row, first)?,
		value: decode_optional(row, first + 1)?,
		included_at: row.get::<_, Option<i64>>(first + 2)?.map(|at| at as u64),
		first_seen: decode_optional(row, first + 3)?,
	})
}
