//! The operation model: each operation's identity and kind, the arguments
//! it was started with, a requested cancellation, an export's coins and
//! release, the wait and the deadline of an operation that runs in steps, and
//! the stored end of an operation that its transactions do not tell.
//!
//! Everything else about an operation is read from its transactions'
//! records. An operation is a group of the durability layer's records,
//! registered under [`OpKey::group`].

use std::collections::BTreeMap;

use const_format::concatcp;
use parity_scale_codec::{Decode, Encode};
use rusqlite::{Connection, OptionalExtension, Row, ToSql, Transaction, named_params, types::Null};
use sp_crypto_hashing::blake2_256;

use super::{
	PurseId,
	ledger::AssetRecord,
	queries::{decode_optional, read_name, read_optional_name, rows},
};
use crate::{durable::GroupId, store::DbError};

/// Names one operation: an identifier the caller chose, within a scope that
/// keeps the caller's own callers apart. The layer gives the scope no
/// meaning; its own operations use the empty scope.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Encode, Decode, uniffi::Record)]
pub struct OpKey {
	/// The caller's scope, such as the product.
	pub scope: Vec<u8>,
	/// The identifier the caller chose and stored before calling.
	pub id: [u8; 32],
}

impl OpKey {
	/// One of the layer's own operations, under the empty scope.
	pub fn own(id: [u8; 32]) -> Self {
		Self { scope: Vec::new(), id }
	}

	/// Whether the layer started this operation itself.
	pub fn is_own(&self) -> bool {
		self.scope.is_empty()
	}

	/// The durability layer's group the operation's records belong to.
	pub fn group(&self) -> GroupId {
		let digest = blake2_256(&(&self.scope, self.id).encode());
		GroupId::new(format!("coinage-op:{}", hex::encode(digest)))
	}
}

/// When a failed attempt of an operation's transaction is built again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode, uniffi::Enum)]
pub enum Retry {
	/// Until this time, in Unix seconds.
	Until(u64),
	/// Until this time, and never after a dispatch failure. A rescue has days
	/// until its deadline, and each failed dispatch of it spends a free token.
	UntilDispatched(u64),
	/// Until 5 minutes after the reclaimed coin was minted, or after `from` if
	/// that is later. The minutes do not run while the mint is open, because the
	/// payee could take a coin that is minted late.
	AfterMint {
		/// When the reclaim was requested, in Unix seconds. An attempt that was built stores
		/// the start of the 5 minutes here, which can be later.
		from: u64,
	},
	/// Never. An input that is not there at the first look ends the transaction.
	Never,
}

/// What an operation does.
///
/// The core database stores the name of the variant, so a variant must not be
/// renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum OpKind {
	/// Moves value between two purses.
	Rebalance,
	/// Drains a purse and closes it.
	Delete,
	/// Loads entries from an external account.
	TopUp,
	/// Moves value out into the external asset.
	Offload,
	/// Hands coin secrets to a payee.
	Export,
	/// Takes back the coins of an export.
	Reclaim,
	/// Claims coins a peer handed over.
	Import,
	/// Finds the assets of other installations.
	Reconstruct,
	/// Unloads entries whose ring is about to expire.
	Rescue,
	/// Recycles a coin into entries.
	Recycle,
}

/// How an offload, a top-up or a reconstruction ended, which its records alone do
/// not say.
///
/// The core database stores the name of the variant, so a variant must not be
/// renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "SCREAMING_SNAKE_CASE")]
pub enum OperationEnd {
	/// An offload or a top-up reached its amount, or a reconstruction's scan
	/// finished.
	Done,
	/// An offload or a top-up ended short of its amount. What it moved until then
	/// is in its records.
	Failed,
	/// The cancellation of an offload or a top-up was requested, and none of its
	/// transactions is open any more.
	Cancelled,
}

/// What an operation that runs in steps waits for before its next step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum StepWait {
	/// This time, in Unix seconds.
	Until(u64),
	/// The next run of the maintenance, which comes with the next block.
	NextRun,
}

/// What [`begin`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begun {
	/// The key was new, and the operation is recorded.
	New,
	/// The key names an operation with the same kind and arguments.
	Existing,
}

/// Why an operation request was refused. Nothing was written.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum OperationError {
	/// The key names an operation with a different kind or arguments.
	#[error("the key names an operation with different arguments")]
	KeyReused,
	/// An export, or one of the layer's own operations, cannot be cancelled.
	#[error("the operation cannot be cancelled")]
	NotCancellable,
	/// No operation has this key.
	#[error("no operation has this key")]
	UnknownOperation,
	/// The store failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// One operation as it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationRecord {
	/// Its key.
	pub key: OpKey,
	/// What it does.
	pub kind: OpKind,
	/// The SCALE encoding of the arguments it was started with.
	pub arguments: Vec<u8>,
	/// Whether a cancellation was requested.
	pub cancel_requested: bool,
	/// For an export, whether it was released.
	pub released: bool,
	/// For an offload or a top-up between two steps, what it waits for.
	pub step_wait: Option<StepWait>,
	/// For a top-up, the time after which it starts no further step, in Unix
	/// seconds. It is not one of the arguments, so a repeated call finds the top-up
	/// although it names a later time.
	pub deadline: Option<u64>,
	/// For an offload, a top-up or a reconstruction, its stored end.
	pub end: Option<OperationEnd>,
	/// For an export, the coins it hands to its payee, with their
	/// denominations, so a joined export returns the same coins.
	pub exported: Vec<AssetRecord>,
}

/// What a delete is started with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DeleteArguments {
	/// The purse it deletes.
	pub purse: PurseId,
	/// The purse its value drains into.
	pub drain_into: PurseId,
}

/// What an import is started with: never the coins' secrets, which the
/// ledger keeps apart until each claim is final.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ImportArguments {
	/// The purse that receives the coins.
	pub into: PurseId,
	/// The accounts the coins are in.
	pub accounts: Vec<[u8; 32]>,
}

/// What a reclaim is started with.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ReclaimArguments {
	/// The export whose coins it takes back.
	pub export: OpKey,
	/// The purse that receives them.
	pub into: PurseId,
}

impl OperationRecord {
	/// The time before which no next step is planned, in Unix seconds. None when the
	/// operation waits for no time.
	pub fn waits_until(&self) -> Option<u64> {
		match self.step_wait? {
			StepWait::Until(until) => Some(until),
			StepWait::NextRun => None,
		}
	}

	/// The arguments the operation was started with, when they decode as a
	/// `T`.
	pub fn arguments_as<T: Decode>(&self) -> Option<T> {
		T::decode(&mut self.arguments.as_slice()).ok()
	}
}

/// Records a new operation, or finds the one `key` already names. The first
/// step of every call that starts an operation, so a repeated call joins the
/// operation instead of starting a second one.
pub fn begin(
	tx: &Transaction<'_>,
	key: &OpKey,
	kind: OpKind,
	arguments: &[u8],
) -> Result<Begun, OperationError> {
	let Some(existing) = read(tx, key)? else {
		insert_operation(tx, key, kind, arguments)?;
		return Ok(Begun::New);
	};
	if existing.kind != kind || existing.arguments != arguments {
		return Err(OperationError::KeyReused);
	}
	Ok(Begun::Existing)
}

fn insert_operation(
	tx: &Transaction<'_>,
	key: &OpKey,
	kind: OpKind,
	arguments: &[u8],
) -> Result<(), DbError> {
	tx.execute(
		r#"
			INSERT INTO coinage_operation (scope, id, kind, arguments)
			VALUES (:scope, :id, :kind, :arguments)
		"#,
		named_params! {
			":scope": key.scope,
			":id": key.id,
			":kind": <&str>::from(kind),
			":arguments": arguments,
		},
	)?;
	Ok(())
}

/// Records that the caller asked to cancel the operation. A request for an
/// operation that has already ended changes nothing that matters and succeeds.
pub fn request_cancel(tx: &Transaction<'_>, key: &OpKey) -> Result<(), OperationError> {
	let existing = read(tx, key)?.ok_or(OperationError::UnknownOperation)?;
	if existing.kind == OpKind::Export || key.is_own() {
		return Err(OperationError::NotCancellable);
	}
	update(tx, key, "cancel_requested", &true)?;
	Ok(())
}

/// Records that an export was released, or given up at start.
pub fn record_release(tx: &Transaction<'_>, export: &OpKey) -> Result<(), DbError> {
	update(tx, export, "released", &true)
}

/// Stores what the operation waits for before its next step.
pub fn record_step_wait(tx: &Transaction<'_>, key: &OpKey, wait: StepWait) -> Result<(), DbError> {
	update(tx, key, "step_wait", &wait.encode())
}

/// Clears the operation's stored wait, when its next step starts.
pub fn clear_step_wait(tx: &Transaction<'_>, key: &OpKey) -> Result<(), DbError> {
	update(tx, key, "step_wait", &Null)
}

/// Stores the time, in Unix seconds, after which a top-up starts no further step.
pub fn record_deadline(tx: &Transaction<'_>, top_up: &OpKey, deadline: u64) -> Result<(), DbError> {
	update(tx, top_up, "deadline", &deadline)
}

/// Stores the end of an offload, a top-up or a reconstruction. No step of it runs
/// after that.
pub fn record_end(tx: &Transaction<'_>, key: &OpKey, end: OperationEnd) -> Result<(), DbError> {
	update(tx, key, "ended", &<&str>::from(end))
}

/// Stores the coins an export hands to its payee.
pub fn record_exported(
	tx: &Transaction<'_>,
	export: &OpKey,
	coins: &[AssetRecord],
) -> Result<(), DbError> {
	update(tx, export, "exported", &coins.encode())
}

/// Every operation, by key.
pub fn all(conn: &Connection) -> Result<BTreeMap<OpKey, OperationRecord>, DbError> {
	rows(conn, SELECT_OPERATIONS, |row| {
		let operation = operation_record(row)?;
		Ok((operation.key.clone(), operation))
	})
}

const SELECT_OPERATIONS: &str = r#"
	SELECT scope, id, kind, arguments, cancel_requested, released, step_wait, deadline, ended,
		exported
	FROM coinage_operation
"#;

const SELECT_OPERATION: &str = concatcp!(
	SELECT_OPERATIONS,
	r#"
	WHERE scope = :scope
		AND id = :id
	"#
);

/// The operation `key` names, if one was begun.
pub fn read(conn: &Connection, key: &OpKey) -> Result<Option<OperationRecord>, DbError> {
	let found = conn
		.query_row(
			SELECT_OPERATION,
			named_params! { ":scope": key.scope, ":id": key.id },
			operation_record,
		)
		.optional()?;
	Ok(found)
}

/// Sets `column` of the operation `key` to `value`.
fn update(
	tx: &Transaction<'_>,
	key: &OpKey,
	column: &str,
	value: &dyn ToSql,
) -> Result<(), DbError> {
	let sql = format!(
		r#"
			UPDATE coinage_operation
			SET {column} = :value
			WHERE scope = :scope
				AND id = :id
		"#
	);
	tx.execute(&sql, named_params! { ":scope": key.scope, ":id": key.id, ":value": value })?;
	Ok(())
}

/// The operation in the columns of [`SELECT_OPERATIONS`].
fn operation_record(row: &Row<'_>) -> rusqlite::Result<OperationRecord> {
	Ok(OperationRecord {
		key: OpKey { scope: row.get(0)?, id: row.get(1)? },
		kind: read_name::<OpKind>(row, "kind")?,
		arguments: row.get(3)?,
		cancel_requested: row.get(4)?,
		released: row.get(5)?,
		step_wait: decode_optional(row, 6)?,
		deadline: row.get(7)?,
		end: read_optional_name::<OperationEnd>(row, "ended")?,
		exported: decode_optional(row, 9)?.unwrap_or_default(),
	})
}

#[cfg(test)]
mod tests;
