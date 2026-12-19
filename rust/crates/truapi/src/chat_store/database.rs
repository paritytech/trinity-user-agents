//! Opening the chat database, completing writes and observing revisions.

use core::future::Future;
use std::{
	path::Path,
	sync::{Arc, Mutex},
};

use futures::{channel::oneshot, stream::BoxStream};
use rusqlite::{Connection, OptionalExtension};

use super::{ChatStoreError, OperationError, Shared, SqliteChatStore, dao, migration};
use crate::{
	Spawner,
	host_logic::chat_rooms::ChatHostRoomSupport,
	store::{Db, DbConfig, DbError, DbLocation},
};

/// What this store keeps of a room configuration. The mobile hosts refuse a
/// configuration other than the default, so the store refuses it too.
pub const CHAT_HOST_SUPPORT: ChatHostRoomSupport =
	ChatHostRoomSupport { product_source: false, reaction_details: false };

/// Check that a reader can query ownership and badge information.
pub fn validate_room_schema(conn: &Connection) -> Result<(), ChatStoreError> {
	// The version alone does not guarantee that readers can determine room ownership.
	conn.prepare(
		r#"SELECT retryable
		   FROM chat_legacy_room_blocks"#,
	)?;
	conn.prepare(
		r#"SELECT owner
		   FROM chat_legacy_room_ownership"#,
	)?;
	conn.prepare(
		r#"SELECT contribution
		   FROM chat_badge_contributions"#,
	)?;
	Ok(())
}

impl SqliteChatStore {
	/// Open or create the chat database at `path` and run its migrations.
	pub async fn open(path: &Path) -> Result<Self, ChatStoreError> {
		let config = DbConfig {
			location: DbLocation::File(path.to_path_buf()),
			migrations: migration::chat_migrations,
			readers: 2,
		};
		let db = Db::open(config).await?;
		db.read_interactive(validate_room_schema).await?;
		Ok(Self {
			shared: Arc::new(Shared {
				db,
				user_actions: Mutex::default(),
				declarations: Mutex::default(),
				refusals: Mutex::default(),
			}),
			worker_owner: None,
			user_action_order: Arc::default(),
		})
	}

	/// Checkpoint the WAL and close every connection.
	pub async fn close(&self) -> Result<(), ChatStoreError> {
		self.shared.db.close().await?;
		Ok(())
	}

	/// The last committed chat revision.
	pub async fn commit_revision(&self) -> Result<u64, ChatStoreError> {
		self.read(commit_revision_in).await
	}
}

/// Run a chat write in one transaction.
///
/// Check the Worker inside the transaction because ownership can change
/// while the writer waits for SQLite.
pub async fn write<T: Send + 'static>(
	store: &SqliteChatStore,
	write: impl FnOnce(&Connection) -> Result<T, ChatStoreError> + Send + 'static,
) -> Result<T, ChatStoreError> {
	let worker = store.worker_owner.map(|owner| (store.clone(), owner));
	store
		.shared
		.db
		.write_interactive(move |tx| {
			if worker.is_some_and(|(store, owner)| !store.owns_user_actions(owner)) {
				return Err(OperationError::OwnerChanged.into());
			}
			write(tx)
		})
		.await
}

/// SQLite can commit after the caller drops its future. Once the job starts,
/// the core must finish the handoff even when nobody waits for the result.
pub async fn complete_write<T: Send + 'static>(
	job: impl Future<Output = Result<T, ChatStoreError>> + Send + 'static,
) -> Result<T, ChatStoreError> {
	let spawner = Spawner::shared_native().map_err(OperationError::Executor)?;
	let (deliver, result) = oneshot::channel();
	spawner.spawn(async move {
		if !deliver.is_canceled() {
			let _ = deliver.send(job.await);
		}
	});
	result.await.map_err(|_| OperationError::WriteInterrupted)?
}

/// Observe the current chat revision and later commits through this database handle.
///
/// The first poll subscribes before reading. Bursts can coalesce into one
/// revision. Read failures yield an error; closing the database ends the stream.
#[must_use = "poll the stream to subscribe to chat revisions"]
pub fn observe_revisions(store: &SqliteChatStore) -> BoxStream<'static, Result<u64, DbError>> {
	store.shared.db.observe(COMMIT_REVISION, |statement| {
		statement.query_row([], |row| row.get::<_, i64>(0)).map(dao::to_u64)
	})
}

const COMMIT_REVISION: &str = r#"
	SELECT commit_revision
	FROM chat_meta
	WHERE id = 1
"#;

/// Read the current committed revision.
pub fn commit_revision_in(conn: &Connection) -> Result<u64, ChatStoreError> {
	let revision: i64 = conn.query_row(COMMIT_REVISION, [], |row| row.get(0))?;
	Ok(dao::to_u64(revision))
}

/// Read the revision of an initialized database, if present.
pub fn some_commit_revision(conn: &Connection) -> Result<Option<u64>, ChatStoreError> {
	let revision: Option<i64> = conn.query_row(COMMIT_REVISION, [], |row| row.get(0)).optional()?;
	revision.map(|value| Ok(dao::to_u64(value))).transpose()
}

/// Advance the revision in the same transaction as the visible change.
pub fn bump_revision(conn: &Connection) -> Result<u64, ChatStoreError> {
	conn.execute(
		r#"UPDATE chat_meta
		   SET commit_revision = commit_revision + 1
		   WHERE id = 1"#,
		[],
	)?;
	commit_revision_in(conn)
}
