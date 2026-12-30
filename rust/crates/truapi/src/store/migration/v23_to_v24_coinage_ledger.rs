//! Schema version 24: the current installation's id, and the ledger of the
//! coinage layer.
//!
//! Every table names an asset by its SCALE encoding.

use rusqlite_migration::M;

/// Creates the table of the current installation's id, which the
/// `installation` module owns and which holds at most one row, and the tables
/// of the coinage ledger:
///
/// * `coinage_purse` has a row for each purse that was ever created. It holds the main purse, id
///   `u32::MAX`, from the start. A purse has a `drain_target` from the start of its deletion on.
///   The target is checked only at the commit, so that purses can be inserted in any order.
///   `origin` says how the purse came into this store. Only the main purse is `INHERENT`.
/// * `coinage_asset` has a row for each coin and entry of this layer. Its `exponent` is null while
///   the value of the asset is not known.
/// * `coinage_counter` holds the next derivation index of each kind of asset.
/// * `coinage_coin_observation` and `coinage_entry_observation` hold what the chain showed last. An
///   asset without a row there was never read.
/// * `coinage_mark` has a row for each asset whose secret an export reserved or handed out.
/// * `coinage_peer_secret` holds the secrets of the peer coins that an import claims, under the key
///   of the import's operation.
/// * `coinage_installation` lists the other installations of the seed, which recovery scans.
/// * `coinage_scan_position` holds how far these scans have come, by installation and purse. The
///   first three values are those of the scan that has not finished yet.
/// * `coinage_setting` holds SCALE-encoded values by name.
pub fn create_coinage_ledger() -> M<'static> {
	M::up(
		r#"
		CREATE TABLE installation (
			slot INTEGER PRIMARY KEY CHECK (slot = 0),
			id BLOB NOT NULL CHECK (length(id) = 32),
			created_at INTEGER NOT NULL
		) STRICT;
		CREATE TABLE coinage_purse (
			id INTEGER PRIMARY KEY CHECK (id BETWEEN 0 AND 4294967295),
			name TEXT NOT NULL,
			created_at INTEGER NOT NULL,
			tag BLOB NOT NULL,
			state TEXT NOT NULL CHECK (state IN ('OPEN', 'DELETING', 'CLOSED')),
			drain_target INTEGER REFERENCES coinage_purse(id) DEFERRABLE INITIALLY DEFERRED,
			origin TEXT NOT NULL CHECK (origin IN ('INHERENT', 'CREATED', 'RECOVERED')),
			CHECK ((state = 'OPEN') = (drain_target IS NULL)),
			CHECK (drain_target != id),
			CHECK (id != 4294967295 OR state = 'OPEN'),
			CHECK ((id = 4294967295) = (origin = 'INHERENT'))
		) STRICT;
		INSERT INTO coinage_purse (id, name, created_at, tag, state, origin)
			VALUES (4294967295, '', unixepoch(), x'', 'OPEN', 'INHERENT');
		CREATE TABLE coinage_asset (
			asset BLOB PRIMARY KEY,
			exponent INTEGER CHECK (exponent BETWEEN 0 AND 63)
		) STRICT;
		CREATE TABLE coinage_counter (
			purse INTEGER NOT NULL,
			installation BLOB NOT NULL,
			kind TEXT NOT NULL CHECK (kind IN ('COIN', 'ENTRY')),
			next INTEGER NOT NULL,
			PRIMARY KEY (purse, installation, kind)
		) STRICT;
		CREATE TABLE coinage_coin_observation (
			asset BLOB PRIMARY KEY,
			observed TEXT NOT NULL CHECK (observed IN ('UP_TO_DATE', 'STALE')),
			state TEXT NOT NULL CHECK (state IN ('ABSENT', 'PRESENT', 'OTHER_INSTANCE')),
			exponent INTEGER CHECK (exponent BETWEEN 0 AND 63),
			age INTEGER,
			locked_until INTEGER,
			first_seen_block INTEGER,
			first_seen_at INTEGER,
			CHECK (CASE state
				WHEN 'PRESENT' THEN exponent IS NOT NULL AND age IS NOT NULL
				ELSE COALESCE(exponent, age, locked_until) IS NULL
			END),
			CHECK ((first_seen_block IS NULL) = (first_seen_at IS NULL))
		) STRICT;
		CREATE TABLE coinage_entry_observation (
			asset BLOB PRIMARY KEY,
			observed TEXT NOT NULL CHECK (observed IN ('UP_TO_DATE', 'STALE')),
			state TEXT NOT NULL CHECK (state IN
				('ABSENT', 'ONBOARDING', 'SUSPENDED', 'UNLOADED', 'INCLUDED')),
			ring INTEGER,
			revision INTEGER,
			page INTEGER,
			position INTEGER,
			members INTEGER,
			included INTEGER,
			closed INTEGER CHECK (closed IN (0, 1)),
			expires_at INTEGER,
			locked_until INTEGER,
			unloaded INTEGER,
			included_at INTEGER,
			first_seen_block INTEGER,
			first_seen_at INTEGER,
			CHECK (CASE
				WHEN state IN ('UNLOADED', 'INCLUDED') THEN
					ring + revision + page + position + members + included + closed IS NOT NULL
				ELSE
					COALESCE(ring, revision, page, position, members, included, closed,
						expires_at, locked_until, unloaded) IS NULL
			END),
			CHECK ((first_seen_block IS NULL) = (first_seen_at IS NULL))
		) STRICT;
		CREATE TABLE coinage_mark (
			asset BLOB PRIMARY KEY,
			committed INTEGER NOT NULL CHECK (committed IN (0, 1)),
			claimed_at INTEGER,
			CHECK (committed = 1 OR claimed_at IS NULL)
		) STRICT;
		CREATE TABLE coinage_peer_secret (
			account BLOB NOT NULL CHECK (length(account) = 32),
			operation_scope BLOB NOT NULL,
			operation_id BLOB NOT NULL CHECK (length(operation_id) = 32),
			secret BLOB NOT NULL CHECK (length(secret) = 64),
			PRIMARY KEY (account, operation_scope, operation_id)
		) STRICT;
		CREATE TABLE coinage_installation (
			id BLOB PRIMARY KEY CHECK (length(id) = 32),
			first_scan_done INTEGER NOT NULL DEFAULT 0 CHECK (first_scan_done IN (0, 1))
		) STRICT;
		CREATE TABLE coinage_scan_position (
			installation BLOB NOT NULL REFERENCES coinage_installation(id),
			purse INTEGER NOT NULL CHECK (purse BETWEEN 0 AND 4294967295),
			next_index INTEGER NOT NULL,
			empty_run INTEGER NOT NULL,
			held_anything INTEGER NOT NULL CHECK (held_anything IN (0, 1)),
			finished_scans_end INTEGER NOT NULL DEFAULT 0,
			PRIMARY KEY (installation, purse)
		) STRICT;
		CREATE TABLE coinage_setting (
			name TEXT PRIMARY KEY,
			value BLOB NOT NULL
		) STRICT;
		"#,
	)
}
