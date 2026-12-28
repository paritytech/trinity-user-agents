//! The rows of the observations, one table for coins and one for entries.

use std::collections::HashMap;

use const_format::concatcp;
use parity_scale_codec::Encode;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, named_params};

use super::{EntryObservation, FirstSeen, Observation, Observed};
use crate::{
	coinage::{
		ledger::{
			Asset,
			chain_reads::{CoinOnChain, CoinRead, EntryOnChain, EntryRead},
		},
		queries::{decode, read_name, rows, unknown_name},
	},
	store::DbError,
};

const SELECT_COINS: &str = r#"
	SELECT asset, observed, state, exponent, age, locked_until, first_seen_block, first_seen_at
	FROM coinage_coin_observation
"#;

const SELECT_COIN: &str = concatcp!(
	SELECT_COINS,
	r#"
	WHERE asset = :asset
	"#
);

const WRITE_COIN: &str = r#"
	INSERT OR REPLACE INTO coinage_coin_observation (
		asset, observed, state, exponent, age, locked_until, first_seen_block, first_seen_at
	)
	VALUES (
		:asset, :observed, :state, :exponent, :age, :locked_until, :first_seen_block, :first_seen_at
	)
"#;

const SELECT_ENTRIES: &str = r#"
	SELECT asset, observed, state, ring, revision, page, position, members, included, closed,
		expires_at, locked_until, unloaded, included_at, first_seen_block, first_seen_at
	FROM coinage_entry_observation
"#;

const SELECT_ENTRY: &str = concatcp!(
	SELECT_ENTRIES,
	r#"
	WHERE asset = :asset
	"#
);

const WRITE_ENTRY: &str = r#"
	INSERT OR REPLACE INTO coinage_entry_observation (
		asset, observed, state, ring, revision, page, position, members, included, closed,
		expires_at, locked_until, unloaded, included_at, first_seen_block, first_seen_at
	)
	VALUES (
		:asset, :observed, :state, :ring, :revision, :page, :position, :members, :included, :closed,
		:expires_at, :locked_until, :unloaded, :included_at, :first_seen_block, :first_seen_at
	)
"#;

/// The stored observation of every coin that was read, by coin.
pub fn all_coin_observations(
	conn: &Connection,
) -> Result<HashMap<Asset, Observation<CoinRead>>, DbError> {
	let stored =
		rows(conn, SELECT_COINS, |row| Ok((decode::<Asset>(row, 0)?, coin_observation(row)?)))?;
	Ok(stored.into_iter().collect())
}

/// The stored observation of every entry that was read, by entry.
pub fn all_entry_observations(
	conn: &Connection,
) -> Result<HashMap<Asset, EntryObservation>, DbError> {
	let stored =
		rows(conn, SELECT_ENTRIES, |row| Ok((decode::<Asset>(row, 0)?, entry_observation(row)?)))?;
	Ok(stored.into_iter().collect())
}

/// The stored observation of `coin`, or none when no read of it has returned.
pub fn read_coin_observation(
	conn: &Connection,
	coin: &Asset,
) -> Result<Option<Observation<CoinRead>>, DbError> {
	let mut statement = conn.prepare_cached(SELECT_COIN)?;
	let params = named_params! { ":asset": coin.encode() };
	Ok(statement.query_row(params, coin_observation).optional()?)
}

/// The stored observation of `entry`, or none when no read of it has returned.
pub fn read_entry_observation(
	conn: &Connection,
	entry: &Asset,
) -> Result<Option<EntryObservation>, DbError> {
	let mut statement = conn.prepare_cached(SELECT_ENTRY)?;
	let params = named_params! { ":asset": entry.encode() };
	Ok(statement.query_row(params, entry_observation).optional()?)
}

/// Stores `observation` in place of the one stored for `coin`.
pub fn write_coin_observation(
	tx: &Transaction<'_>,
	coin: &Asset,
	observation: &Observation<CoinRead>,
) -> Result<(), DbError> {
	let Observation { value, observed, first_seen } = observation;
	let (state, present) = match value {
		CoinRead::Absent => ("ABSENT", None),
		CoinRead::Present(present) => ("PRESENT", Some(present)),
		CoinRead::OtherInstance => ("OTHER_INSTANCE", None),
	};
	tx.prepare_cached(WRITE_COIN)?.execute(named_params! {
		":asset": coin.encode(),
		":observed": <&str>::from(*observed),
		":state": state,
		":exponent": present.map(|coin| coin.exponent),
		":age": present.map(|coin| coin.age),
		":locked_until": present.and_then(|coin| coin.locked_until),
		":first_seen_block": first_seen.map(|first| first.block),
		":first_seen_at": first_seen.map(|first| first.at),
	})?;
	Ok(())
}

/// Stores `observation` in place of the one stored for `entry`.
pub fn write_entry_observation(
	tx: &Transaction<'_>,
	entry: &Asset,
	observation: &EntryObservation,
) -> Result<(), DbError> {
	let EntryObservation { observation, included_at } = observation;
	let Observation { value, observed, first_seen } = observation;
	let (state, in_ring) = match value {
		EntryRead::Absent => ("ABSENT", None),
		EntryRead::Onboarding => ("ONBOARDING", None),
		EntryRead::Suspended => ("SUSPENDED", None),
		EntryRead::Unloaded(in_ring) => ("UNLOADED", Some(in_ring)),
		EntryRead::Included(in_ring) => ("INCLUDED", Some(in_ring)),
	};
	tx.prepare_cached(WRITE_ENTRY)?.execute(named_params! {
		":asset": entry.encode(),
		":observed": <&str>::from(*observed),
		":state": state,
		":ring": in_ring.map(|entry| entry.ring),
		":revision": in_ring.map(|entry| entry.revision),
		":page": in_ring.map(|entry| entry.page),
		":position": in_ring.map(|entry| entry.position),
		":members": in_ring.map(|entry| entry.members),
		":included": in_ring.map(|entry| entry.included),
		":closed": in_ring.map(|entry| entry.closed),
		":expires_at": in_ring.and_then(|entry| entry.expires_at),
		":locked_until": in_ring.and_then(|entry| entry.locked_until),
		":unloaded": in_ring.and_then(|entry| entry.unloaded),
		":included_at": included_at,
		":first_seen_block": first_seen.map(|first| first.block),
		":first_seen_at": first_seen.map(|first| first.at),
	})?;
	Ok(())
}

fn coin_observation(row: &Row<'_>) -> rusqlite::Result<Observation<CoinRead>> {
	Ok(Observation {
		value: coin_read(row)?,
		observed: read_name::<Observed>(row, "observed")?,
		first_seen: first_seen(row)?,
	})
}

fn entry_observation(row: &Row<'_>) -> rusqlite::Result<EntryObservation> {
	let observation = Observation {
		value: entry_read(row)?,
		observed: read_name::<Observed>(row, "observed")?,
		first_seen: first_seen(row)?,
	};
	Ok(EntryObservation { observation, included_at: row.get("included_at")? })
}

fn coin_read(row: &Row<'_>) -> rusqlite::Result<CoinRead> {
	let state: String = row.get("state")?;
	match state.as_str() {
		"ABSENT" => Ok(CoinRead::Absent),
		"PRESENT" => Ok(CoinRead::Present(CoinOnChain {
			exponent: row.get("exponent")?,
			age: row.get("age")?,
			locked_until: row.get("locked_until")?,
		})),
		"OTHER_INSTANCE" => Ok(CoinRead::OtherInstance),
		other => Err(unknown_name("coin state", other)),
	}
}

fn entry_read(row: &Row<'_>) -> rusqlite::Result<EntryRead> {
	let state: String = row.get("state")?;
	match state.as_str() {
		"ABSENT" => Ok(EntryRead::Absent),
		"ONBOARDING" => Ok(EntryRead::Onboarding),
		"SUSPENDED" => Ok(EntryRead::Suspended),
		"UNLOADED" => entry_in_ring(row).map(EntryRead::Unloaded),
		"INCLUDED" => entry_in_ring(row).map(EntryRead::Included),
		other => Err(unknown_name("entry state", other)),
	}
}

fn entry_in_ring(row: &Row<'_>) -> rusqlite::Result<EntryOnChain> {
	Ok(EntryOnChain {
		ring: row.get("ring")?,
		revision: row.get("revision")?,
		page: row.get("page")?,
		position: row.get("position")?,
		members: row.get("members")?,
		included: row.get("included")?,
		closed: row.get("closed")?,
		expires_at: row.get("expires_at")?,
		locked_until: row.get("locked_until")?,
		unloaded: row.get("unloaded")?,
	})
}

/// The columns are both null or both set.
fn first_seen(row: &Row<'_>) -> rusqlite::Result<Option<FirstSeen>> {
	let Some(block) = row.get("first_seen_block")? else { return Ok(None) };
	Ok(Some(FirstSeen { block, at: row.get("first_seen_at")? }))
}
