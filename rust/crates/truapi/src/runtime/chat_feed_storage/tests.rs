use std::{
	collections::VecDeque,
	sync::{
		Mutex,
		atomic::{AtomicUsize, Ordering},
	},
};

use futures::{FutureExt, executor::block_on, future::BoxFuture};
use truapi::latest::{self, HostChatUpdateFeedError};

use super::APPLY_ATTEMPTS;
use crate::{
	host_logic::chat_rooms::{
		ChatFeedApply, ChatFeedApplyOutcome, ChatFeedRead, ChatFeedRoomSnapshot, ChatMessageAuthor,
		ChatStoredMessage,
	},
	latest::{GenericError, HostChatUpdateFeedRequest},
	platform::{
		ChatFeedOutcome, ChatFeedStorage, ChatPlatform, ProductContext, ProductId,
		mock::MockPlatform,
	},
};

const ROOM: &str = "lobby";

/// Another writer that commits before the next write of the core reaches the
/// mock.
type Competitor = Box<dyn FnOnce(MockPlatform) -> BoxFuture<'static, ()> + Send>;

/// How a write fails.
#[derive(Clone, Copy)]
enum ApplyFailure {
	/// The host fails before it commits.
	BeforeCommit,
	/// The host commits, and the answer is lost.
	AfterCommit,
}

/// The mock's store, with a schedule the test controls around it.
struct Scheduled {
	mock: MockPlatform,
	competitors: Mutex<VecDeque<Competitor>>,
	failure: Mutex<Option<ApplyFailure>>,
	/// Both reads wait here, so two updates read before either writes.
	read_barrier: Option<async_lock::Barrier>,
	/// A write waits here before it reaches the mock.
	apply_gate: Option<futures::future::Shared<futures::channel::oneshot::Receiver<()>>>,
	reads: AtomicUsize,
	applies: AtomicUsize,
}

impl Scheduled {
	fn new(mock: &MockPlatform) -> Self {
		Self {
			mock: mock.clone(),
			competitors: Mutex::new(VecDeque::new()),
			failure: Mutex::new(None),
			read_barrier: None,
			apply_gate: None,
			reads: AtomicUsize::new(0),
			applies: AtomicUsize::new(0),
		}
	}

	fn before_apply(self, competitor: Competitor) -> Self {
		self.competitors.lock().unwrap().push_back(competitor);
		self
	}

	fn calls(&self) -> (usize, usize) {
		(self.reads.load(Ordering::SeqCst), self.applies.load(Ordering::SeqCst))
	}
}

#[async_trait::async_trait]
impl ChatFeedStorage for Scheduled {
	async fn read_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		read: ChatFeedRead,
	) -> Result<Option<ChatFeedRoomSnapshot>, GenericError> {
		self.reads.fetch_add(1, Ordering::SeqCst);
		let snapshot = self.mock.read_chat_feed(product, room_id, read).await;
		if let Some(barrier) = &self.read_barrier {
			barrier.wait().await;
		}
		snapshot
	}

	async fn apply_chat_feed(
		&self,
		product: &ProductContext,
		room_id: &str,
		apply: ChatFeedApply,
	) -> Result<ChatFeedApplyOutcome, GenericError> {
		self.applies.fetch_add(1, Ordering::SeqCst);
		if let Some(gate) = &self.apply_gate {
			gate.clone().await.expect("the gate opens");
		}
		let competitor = self.competitors.lock().unwrap().pop_front();
		if let Some(competitor) = competitor {
			competitor(self.mock.clone()).await;
		}
		let lost = || GenericError { reason: "the host lost the answer".into() };
		let failure = *self.failure.lock().unwrap();
		match failure {
			Some(ApplyFailure::BeforeCommit) => return Err(lost()),
			Some(ApplyFailure::AfterCommit) => {
				self.mock.apply_chat_feed(product, room_id, apply).await?;
				return Err(lost());
			},
			None => {},
		}
		self.mock.apply_chat_feed(product, room_id, apply).await
	}
}

fn product() -> ProductContext {
	ProductContext::new(ProductId::for_test("mock.dot"))
}

fn hosted_room() -> MockPlatform {
	let mock = MockPlatform::new();
	block_on(create_room(&mock, Default::default()));
	mock
}

async fn create_room(mock: &MockPlatform, config: latest::ChatRoomConfig) {
	mock.create_chat_room(
		&product(),
		ROOM.to_string(),
		latest::HostChatCreateRoomRequest {
			room_id_source: ROOM.to_string(),
			name: "lobby room".to_string(),
			icon: None,
			config,
		},
	)
	.await
	.expect("the mock creates the room");
}

fn new_message(message_id: &str, reply_to: Option<&str>) -> latest::ChatFeedUpdate {
	latest::ChatFeedUpdate::New(latest::ChatMessage {
		message_id: message_id.to_string(),
		origin: latest::ChatMessageOrigin { participant_id: "product".to_string() },
		timestamp: 1,
		body: latest::ChatMessageBody::Text { text: "hi".to_string() },
		status: latest::ChatMessageStatus::Sent,
		reply: reply_to.map(|id| latest::ChatReply { message_id: id.to_string(), preview: None }),
		edited_at: None,
		reactions: Vec::new(),
		request: false,
	})
}

fn edit(message_id: &str) -> latest::ChatFeedUpdate {
	latest::ChatFeedUpdate::Edited {
		message_id: message_id.to_string(),
		body: latest::ChatMessageBody::Text { text: "edited".to_string() },
		edited_at: 2,
	}
}

fn delete(message_id: &str) -> latest::ChatFeedUpdate {
	latest::ChatFeedUpdate::Deleted { message_id: message_id.to_string() }
}

async fn update(
	storage: &dyn ChatFeedStorage,
	update: latest::ChatFeedUpdate,
) -> Result<ChatFeedOutcome, GenericError> {
	super::update_feed_through_storage(
		storage,
		&product(),
		HostChatUpdateFeedRequest { room_id: ROOM.to_string(), update },
	)
	.await
}

/// A writer that sends `change` through the core, straight to the mock.
fn competing(change: latest::ChatFeedUpdate) -> Competitor {
	Box::new(move |mock| {
		async move {
			update(&mock, change).await.expect("the competing write is answered");
		}
		.boxed()
	})
}

/// A writer that stores a message of the user under `stored_id`.
fn user_writes(stored_id: &'static str) -> Competitor {
	Box::new(move |mock| {
		async move {
			mock.store_user_chat_message(ROOM, stored_id).expect("the room is hosted");
		}
		.boxed()
	})
}

fn refused(error: HostChatUpdateFeedError) -> Result<ChatFeedOutcome, GenericError> {
	Ok(ChatFeedOutcome::Refused { error })
}

fn stored_messages(mock: &MockPlatform) -> Vec<ChatStoredMessage> {
	mock.chat_room_declarations(ROOM).map(|room| room.messages).unwrap_or_default()
}

fn applied_updates(mock: &MockPlatform) -> usize {
	mock.chat_room_declarations(ROOM).map_or(0, |room| room.feed.len())
}

fn product_message(stored_id: &str) -> ChatStoredMessage {
	ChatStoredMessage { stored_id: stored_id.to_string(), author: ChatMessageAuthor::Product }
}

#[test]
fn only_a_store_with_history_receives_an_accepted_noop() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let status = latest::ChatFeedUpdate::StatusChanged {
		message_id: "m1".into(),
		status: latest::ChatMessageStatus::Read,
	};
	let storage = Scheduled::new(&mock);
	assert_eq!(block_on(update(&storage, status.clone())), Ok(ChatFeedOutcome::Applied));
	assert_eq!(storage.calls(), (1, 0));
	assert_eq!(block_on(update(&mock, status.clone())), Ok(ChatFeedOutcome::Applied));
	let room = mock.chat_room_declarations(ROOM).unwrap();
	assert_eq!(room.messages, vec![product_message("lobby/m1")]);
	assert_eq!(room.feed.len(), 2);
	assert_eq!(room.feed[1].update, status);
}

// Two `New` updates with the same id both read an empty room. The second
// write finds the first one, writes nothing, and the core answers
// `DuplicateMessage` from the fresh facts, without a third write.
#[test]
fn two_new_messages_with_one_id_store_one() {
	let mock = hosted_room();
	let storage =
		Scheduled { read_barrier: Some(async_lock::Barrier::new(2)), ..Scheduled::new(&mock) };

	let (first, second) = block_on(futures::future::join(
		update(&storage, new_message("m7", None)),
		update(&storage, new_message("m7", None)),
	));

	let outcomes = [first, second];
	let count = |outcome: Result<ChatFeedOutcome, GenericError>| {
		outcomes.iter().filter(|answered| **answered == outcome).count()
	};
	assert_eq!(
		(
			count(Ok(ChatFeedOutcome::Applied)),
			count(refused(HostChatUpdateFeedError::DuplicateMessage)),
			storage.calls()
		),
		(1, 1, (2, 2)),
		"{outcomes:?}"
	);
	assert_eq!(stored_messages(&mock), vec![product_message("lobby/m7")]);
	assert_eq!(applied_updates(&mock), 1, "the refused update is not recorded");
}

// A delete that commits between the read and the write of an edit leaves the
// edit nothing to change.
#[test]
fn an_edit_after_a_competing_delete_is_an_unknown_message() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let storage = Scheduled::new(&mock).before_apply(competing(delete("m1")));

	assert_eq!(
		(block_on(update(&storage, edit("m1"))), storage.calls()),
		(refused(HostChatUpdateFeedError::UnknownMessage), (1, 1))
	);
	assert_eq!(stored_messages(&mock), vec![]);
	assert_eq!(applied_updates(&mock), 2, "the new message and the delete");
}

// A room deleted between the read and the write reads as no room. The store
// answers that with `Changed`, and the core refuses the update without a
// second write.
#[test]
fn a_room_deleted_before_the_write_is_an_unknown_room() {
	let mock = hosted_room();
	let storage = Scheduled::new(&mock).before_apply(Box::new(|mock| {
		async move {
			mock.delete_chat_room(
				&product(),
				latest::HostChatDeleteRoomRequest { room_id: ROOM.to_string() },
			)
			.await
			.expect("the mock deletes the room");
		}
		.boxed()
	}));

	assert_eq!(
		(block_on(update(&storage, new_message("m1", None))), storage.calls()),
		(refused(HostChatUpdateFeedError::UnknownRoom), (1, 1))
	);
	assert_eq!(mock.chat_room_declarations(ROOM), None);
}

// The message the product meant is gone, and the user now has a message at
// its id: the delete refuses instead of removing the user's message.
#[test]
fn a_delete_after_the_message_changed_author_is_refused() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let storage = Scheduled::new(&mock).before_apply(Box::new(|mock| {
		async move {
			update(&mock, delete("m1")).await.unwrap();
			mock.store_user_chat_message(ROOM, "lobby/m1").unwrap();
		}
		.boxed()
	}));

	assert_eq!(
		block_on(update(&storage, delete("m1"))),
		refused(HostChatUpdateFeedError::NotOwner)
	);
	assert_eq!(
		stored_messages(&mock),
		vec![ChatStoredMessage { stored_id: "lobby/m1".into(), author: ChatMessageAuthor::User }]
	);
}

// A change that leaves the decision the same is decided again and written
// once more, from the facts the host read inside its transaction.
#[test]
fn a_changed_room_is_decided_again_and_written_once() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let storage = Scheduled::new(&mock).before_apply(user_writes("m1"));

	assert_eq!(
		(block_on(update(&storage, delete("m1"))), storage.calls()),
		(Ok(ChatFeedOutcome::Applied), (1, 2))
	);
	assert_eq!(
		stored_messages(&mock),
		vec![ChatStoredMessage { stored_id: "m1".into(), author: ChatMessageAuthor::User }],
		"the pushed message is deleted, the user's message stays"
	);
}

// A room that changes before every write is a host failure after
// `APPLY_ATTEMPTS` writes, and nothing is written.
#[test]
fn a_room_that_keeps_changing_fails_without_a_write() {
	let mock = hosted_room();
	let storage = Scheduled::new(&mock)
		.before_apply(user_writes("q1"))
		.before_apply(user_writes("lobby/q1"));

	let outcome = block_on(update(&storage, new_message("m1", Some("q1"))));

	assert!(outcome.is_err(), "{outcome:?}");
	assert_eq!(storage.calls(), (1, APPLY_ATTEMPTS));
	assert_eq!(applied_updates(&mock), 0);
	assert!(!stored_messages(&mock).contains(&product_message("lobby/m1")));
}

#[test]
fn a_write_that_fails_before_the_commit_is_not_sent_again() {
	let mock = hosted_room();
	let storage = Scheduled::new(&mock);
	*storage.failure.lock().unwrap() = Some(ApplyFailure::BeforeCommit);

	assert!(block_on(update(&storage, new_message("m1", None))).is_err());
	assert_eq!(storage.calls(), (1, 1));
	assert_eq!((stored_messages(&mock), applied_updates(&mock)), (vec![], 0));
}

// The host committed and the answer was lost. The core does not write again,
// so the message is stored once; a product that sends the update again learns
// that the message exists.
#[test]
fn a_write_with_a_lost_answer_is_not_replayed() {
	let mock = hosted_room();
	let storage = Scheduled::new(&mock);
	*storage.failure.lock().unwrap() = Some(ApplyFailure::AfterCommit);

	assert!(block_on(update(&storage, new_message("m1", None))).is_err());
	assert_eq!(storage.calls(), (1, 1));
	assert_eq!(
		block_on(update(&mock, new_message("m1", None))),
		refused(HostChatUpdateFeedError::DuplicateMessage)
	);
	assert_eq!(
		(stored_messages(&mock), applied_updates(&mock)),
		(vec![product_message("lobby/m1")], 1)
	);
}

// A call dropped before its write reaches the host writes nothing.
#[test]
fn a_dropped_update_writes_nothing() {
	let mock = hosted_room();
	let (open, gate) = futures::channel::oneshot::channel::<()>();
	let storage = Scheduled { apply_gate: Some(gate.shared()), ..Scheduled::new(&mock) };

	let call = update(&storage, new_message("m1", None));
	assert!(call.now_or_never().is_none(), "the write waits at the gate");
	drop(open);

	assert_eq!(storage.calls(), (1, 1));
	assert_eq!((stored_messages(&mock), applied_updates(&mock)), (vec![], 0));
}

// Ids name messages, not versions of them. A message deleted and stored again
// with the same id and author reads as it did, so an edit decided before that
// applies to the new message. Comparing more facts cannot tell them apart.
#[test]
fn a_recreated_message_is_the_same_message() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let storage = Scheduled::new(&mock).before_apply(Box::new(|mock| {
		async move {
			update(&mock, delete("m1")).await.unwrap();
			update(&mock, new_message("m1", None)).await.unwrap();
		}
		.boxed()
	}));

	assert_eq!(
		(block_on(update(&storage, edit("m1"))), storage.calls()),
		(Ok(ChatFeedOutcome::Applied), (1, 1))
	);
}

// The product moved its room to `product_source` between the read and the
// write. The write checks the configuration, so the core decides again with
// the new one and the host only shows the edit.
#[test]
fn a_configuration_change_is_decided_again() {
	let mock = hosted_room();
	block_on(update(&mock, new_message("m1", None))).unwrap();
	let storage = Scheduled::new(&mock).before_apply(Box::new(|mock| {
		async move {
			create_room(
				&mock,
				latest::ChatRoomConfig { product_source: true, ..Default::default() },
			)
			.await;
		}
		.boxed()
	}));

	assert_eq!(
		(block_on(update(&storage, edit("m1"))), storage.calls()),
		(Ok(ChatFeedOutcome::Applied), (1, 2))
	);
	assert_eq!(
		mock.chat_room_declarations(ROOM)
			.and_then(|room| room.feed.last().map(|record| record.persist)),
		Some(false),
		"the edit is shown, not stored"
	);
}
