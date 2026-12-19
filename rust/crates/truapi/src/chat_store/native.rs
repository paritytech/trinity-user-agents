//! The app's store handle, revision watch and read-only file checks.

use core::fmt;
use std::{
	path::Path,
	sync::{Arc, Mutex},
};

use futures::stream::StreamExt;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::watch;

use super::{
	CHAT_SCHEMA_VERSION, ChatBadgeProjection, ChatStoreError, ChatStoreStatus, NativeChatRefusal,
	NativeChatRefusalObserver, NativeChatRevisionObserver, NativeChatStore, OperationError,
	RevisionWatch, SqliteChatStore, database, queries,
};
use crate::{NativeSubscription, ProductId, Spawner, store::DbError};

const BUSY_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(5);

impl fmt::Debug for NativeChatRefusal {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("NativeChatRefusal")
			.field("message_id", &self.message_id)
			.field("action", &self.action)
			.field("reason", &self.reason.as_ref().map(|_| ".."))
			.finish()
	}
}

impl RevisionWatch {
	fn start(store: &SqliteChatStore, spawner: &Spawner) -> Self {
		let (sender, latest) = watch::channel(None);
		let mut revisions = store.observe_revisions();
		let observation = spawner.spawn_observation(async move {
			while let Some(result) = revisions.next().await {
				match result {
					Ok(revision) => {
						sender.send_replace(Some(Ok(revision)));
					},
					Err(DbError::Closed) => break,
					Err(error) => {
						sender.send_replace(Some(Err(error.into())));
						break;
					},
				}
			}
		});
		Self { latest, _observation: observation }
	}

	async fn follow(self: Arc<Self>, observer: Arc<dyn NativeChatRevisionObserver>) {
		let mut updates = self.latest.clone();
		loop {
			let current = updates.borrow_and_update().clone();
			match current {
				Some(Ok(revision)) => observer.on_revision(revision),
				Some(Err(error)) => return observer.on_error(error),
				None => {},
			}
			if updates.changed().await.is_err() {
				return observer.on_complete();
			}
		}
	}
}

impl crate::host_internal::chat_store::NativeChatStoreExt for NativeChatStore {
	fn core(&self) -> Arc<SqliteChatStore> {
		Arc::clone(&self.store)
	}
}

/// Open or create the chat database at `path`, applying its migrations.
pub fn open_chat_store(path: String) -> Result<Arc<NativeChatStore>, ChatStoreError> {
	let store = futures::executor::block_on(async {
		let store = SqliteChatStore::open(Path::new(&path)).await?;
		store.fail_interrupted_sends().await?;
		Ok::<_, ChatStoreError>(store)
	})?;
	Ok(Arc::new(NativeChatStore { store: Arc::new(store), revisions: Mutex::default() }))
}

/// Read the database schema and revision without migrating or starting the runtime.
pub fn check_chat_store(path: String) -> Result<ChatStoreStatus, ChatStoreError> {
	let conn = open_read_only(Path::new(&path))?;
	let schema_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
	let ready = schema_version == CHAT_SCHEMA_VERSION;
	let commit_revision = if ready {
		database::validate_room_schema(&conn)?;
		database::some_commit_revision(&conn)?
	} else {
		None
	};
	Ok(ChatStoreStatus {
		path,
		schema_version,
		expected_schema_version: CHAT_SCHEMA_VERSION,
		ready,
		commit_revision,
	})
}

/// Read the app badge only if the store has the expected schema.
pub fn chat_store_badge_projection(path: String) -> Result<ChatBadgeProjection, ChatStoreError> {
	let conn = open_read_only(Path::new(&path))?;
	let schema_version: u32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
	if schema_version != CHAT_SCHEMA_VERSION {
		return Err(ChatStoreError::SchemaNotReady {
			found: schema_version,
			expected: CHAT_SCHEMA_VERSION,
		});
	}
	database::validate_room_schema(&conn)?;
	queries::query_badge_projection(&conn)
}

/// Share a single database observation across the active native readers.
///
/// # Panics
/// Panics if another thread panicked while setting up the shared observation.
pub fn observe_revisions(
	handle: &NativeChatStore,
	observer: Arc<dyn NativeChatRevisionObserver>,
) -> Result<Arc<NativeSubscription>, ChatStoreError> {
	let spawner = Spawner::shared_native().map_err(OperationError::Executor)?;
	let mut active = handle.revisions.lock().expect("chat observation lock poisoned");
	let current = active.upgrade().filter(|watch| {
		watch.latest.has_changed().is_ok() && !matches!(*watch.latest.borrow(), Some(Err(_)))
	});
	let watch = current.unwrap_or_else(|| {
		let watch = Arc::new(RevisionWatch::start(&handle.store, &spawner));
		*active = Arc::downgrade(&watch);
		watch
	});
	Ok(spawner.spawn_observation(watch.follow(observer)))
}

/// Deliver refusals only to the observer of this product and room.
pub fn observe_refusals(
	handle: &NativeChatStore,
	product_id: ProductId,
	room_id: String,
	observer: Arc<dyn NativeChatRefusalObserver>,
) -> Result<Arc<NativeSubscription>, ChatStoreError> {
	let spawner = Spawner::shared_native().map_err(OperationError::Executor)?;
	let mut refusals = handle.store.subscribe_refusals(&product_id, &room_id);
	Ok(spawner.spawn_observation(async move {
		while let Some(refusal) = refusals.next().await {
			observer.on_refusal(refusal);
		}
	}))
}

fn open_read_only(path: &Path) -> Result<Connection, ChatStoreError> {
	let conn = Connection::open_with_flags(
		path,
		OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
	)?;
	conn.busy_timeout(BUSY_TIMEOUT)?;
	Ok(conn)
}
