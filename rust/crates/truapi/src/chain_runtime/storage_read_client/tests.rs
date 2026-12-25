use core::time::Duration;
use std::{
	collections::VecDeque,
	sync::atomic::{AtomicUsize, Ordering},
};

use futures::{FutureExt, StreamExt, pin_mut};

use super::*;
use crate::{
	Spawner,
	chain_runtime::{RuntimeChainProvider, runtime_call_cache::RuntimeCallCache},
	host_rpc_client::HostRpcClient,
	test_support::{ScriptedProvider, notification_sender, wait_for_sent},
};

const FOLLOW_ID: &str = "FOLLOW";
const BLOCK: &str = "0x1111111111111111111111111111111111111111111111111111111111111111";

/// How long a test waits for an event it expects.
const EVENT_WAIT: Duration = Duration::from_secs(5);
/// How long a test watches for an event it expects not to come.
const QUIET_WAIT: Duration = Duration::from_millis(300);

/// What the node does with one storage read.
enum Answer {
	/// Starts as many items as it has `slots` for, then reports them and ends
	/// the operation in the same burst as its reply.
	Start { slots: usize },
	/// Starts every item and reports nothing yet.
	StartQuietly,
	/// Has no slot for any item.
	LimitReached,
	/// Answers with a json-rpc error.
	Fail,
	/// Leaves the reply to the test.
	NoReply,
}

/// A node whose follows are all `FOLLOW`, which answers the storage reads it
/// is sent with `answers`, in order. The n-th read is operation `op-n`, and
/// each item's value is its key.
fn node(answers: Vec<Answer>) -> ScriptedProvider {
	scripted_node(answers, true)
}

/// A [`node`] that never answers a stop.
fn node_ignoring_stops(answers: Vec<Answer>) -> ScriptedProvider {
	scripted_node(answers, false)
}

fn scripted_node(answers: Vec<Answer>, answers_stops: bool) -> ScriptedProvider {
	let answers = Mutex::new(VecDeque::from(answers));
	let reads = AtomicUsize::new(0);
	ScriptedProvider::with_frames(move |request| {
		let request: Value = serde_json::from_str(request).unwrap();
		let reply = |result: Value| {
			json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string()
		};
		match request["method"].as_str() {
			Some(FOLLOW) => vec![reply(json!(FOLLOW_ID))],
			Some(CONTINUE) => vec![reply(Value::Null)],
			Some(STOP_OPERATION) if answers_stops => vec![reply(Value::Null)],
			Some(STORAGE) => {
				let operation_id = format!("op-{}", reads.fetch_add(1, Ordering::SeqCst) + 1);
				let keys: Vec<Value> = request["params"][2]
					.as_array()
					.unwrap()
					.iter()
					.map(|item| item["key"].clone())
					.collect();
				let answer = answers.lock().unwrap().pop_front().expect("an answer for every read");
				match answer {
					Answer::Start { slots } => {
						let started = slots.min(keys.len());
						let items: Vec<Value> = keys[..started]
							.iter()
							.map(|key| json!({"key": key, "value": key}))
							.collect();
						vec![
							reply(json!({
								"result": "started",
								"operationId": operation_id,
								"discardedItems": keys.len() - started,
							})),
							follow_event(json!({
								"event": "operationStorageItems",
								"operationId": operation_id,
								"items": items,
							})),
							follow_event(done(&operation_id)),
						]
					},
					Answer::StartQuietly => vec![reply(json!({
						"result": "started",
						"operationId": operation_id,
						"discardedItems": 0,
					}))],
					Answer::LimitReached => vec![reply(json!({"result": "limitReached"}))],
					Answer::Fail => vec![
						json!({
							"jsonrpc": "2.0",
							"id": request["id"],
							"error": {"code": -32000, "message": "the node failed"},
						})
						.to_string(),
					],
					Answer::NoReply => Vec::new(),
				}
			},
			_ => Vec::new(),
		}
	})
}

fn follow_event(result: Value) -> String {
	json!({
		"jsonrpc": "2.0",
		"method": "chainHead_v1_followEvent",
		"params": {"subscription": FOLLOW_ID, "result": result},
	})
	.to_string()
}

fn key(index: u8) -> String {
	format!("0x{index:02x}")
}

fn keys(indices: &[u8]) -> Vec<String> {
	indices.iter().copied().map(key).collect()
}

/// The event reporting the items `indices` of operation `operation_id`.
fn items(operation_id: &str, indices: &[u8]) -> Value {
	let items: Vec<Value> = indices
		.iter()
		.map(|&index| json!({"key": key(index), "value": key(index)}))
		.collect();
	json!({"event": "operationStorageItems", "operationId": operation_id, "items": items})
}

/// The event failing operation `operation_id`.
fn failure(operation_id: &str) -> Value {
	json!({"event": OPERATION_ERROR, "operationId": operation_id, "error": "the block was pruned"})
}

/// The event pausing operation `operation_id` until it is continued.
fn pause(operation_id: &str) -> Value {
	json!({"event": "operationWaitingForContinue", "operationId": operation_id})
}

fn done(operation_id: &str) -> Value {
	json!({"event": STORAGE_DONE, "operationId": operation_id})
}

/// The client of a connection to `provider`, with its follow open.
fn open(provider: &ScriptedProvider) -> (StorageReadClient, RawRpcSubscription) {
	let connection = futures::executor::block_on(provider.connect(vec![0xab; 32])).unwrap();
	let client = StorageReadClient::new(RuntimeCallClient::new(
		HostRpcClient::new(connection, Spawner::for_test()),
		vec![0xab; 32],
		RuntimeCallCache::default(),
	));
	let follow = futures::executor::block_on(client.subscribe_raw(
		FOLLOW,
		Some(raw(&json!([false]))),
		"chainHead_v1_unfollow",
	))
	.unwrap();
	(client, follow)
}

fn read_params(indices: &[u8]) -> Option<Box<RawValue>> {
	let query: Vec<Value> = indices
		.iter()
		.map(|&index| json!({"key": key(index), "type": "value"}))
		.collect();
	Some(raw(&json!([FOLLOW_ID, BLOCK, query, null])))
}

/// Reads the items `indices` and returns the reply the caller gets.
fn read(client: &StorageReadClient, indices: &[u8]) -> Value {
	let reply =
		futures::executor::block_on(client.request_raw(STORAGE, read_params(indices))).unwrap();
	serde_json::from_str(reply.get()).unwrap()
}

/// Stops `operation_id` and returns the reply the caller gets.
fn stop(client: &StorageReadClient, operation_id: &str) -> Value {
	let params = Some(raw(&json!([FOLLOW_ID, operation_id])));
	let reply = futures::executor::block_on(client.request_raw(STOP_OPERATION, params)).unwrap();
	serde_json::from_str(reply.get()).unwrap()
}

/// The next event of `follow`, if one arrives within `wait`. Polling the
/// follow is also what starts the parts of a partial read.
fn next_event(follow: &mut RawRpcSubscription, wait: Duration) -> Option<Value> {
	futures::executor::block_on(async {
		let next = follow.stream.next().fuse();
		let deadline = futures_timer::Delay::new(wait).fuse();
		pin_mut!(next, deadline);
		futures::select! {
			event = next => event.map(|event| serde_json::from_str(event.unwrap().get()).unwrap()),
			() = deadline => None,
		}
	})
}

/// The events of `follow` up to the one that ends `operation_id`.
fn events_until_end(follow: &mut RawRpcSubscription, operation_id: &str) -> Vec<Value> {
	let mut events = Vec::new();
	loop {
		let event = next_event(follow, EVENT_WAIT).expect("the operation ends");
		let ends = event["operationId"] == operation_id &&
			ends_storage_operation(event["event"].as_str().unwrap_or_default());
		events.push(event);
		if ends {
			return events;
		}
	}
}

/// The keys of every storage read sent to the node, in order.
fn storage_reads(provider: &ScriptedProvider) -> Vec<Vec<String>> {
	provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.map(|request| serde_json::from_str::<Value>(request).unwrap())
		.filter(|request| request["method"] == STORAGE)
		.map(|request| {
			request["params"][2]
				.as_array()
				.unwrap()
				.iter()
				.map(|item| item["key"].as_str().unwrap().to_string())
				.collect()
		})
		.collect()
}

/// The operations the client asked the node to stop, in order.
fn stopped_operations(provider: &ScriptedProvider) -> Vec<String> {
	provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.map(|request| serde_json::from_str::<Value>(request).unwrap())
		.filter(|request| request["method"] == STOP_OPERATION)
		.map(|request| request["params"][1].as_str().unwrap().to_string())
		.collect()
}

/// Every request sent to the node after the follow, in order: `read` with the
/// keys of a storage read, `continue` and `stop` with the operation they name.
fn requests(provider: &ScriptedProvider) -> Vec<String> {
	provider
		.sent
		.lock()
		.unwrap()
		.iter()
		.map(|request| serde_json::from_str::<Value>(request).unwrap())
		.filter_map(|request| match request["method"].as_str()? {
			STORAGE => {
				let keys: Vec<&str> = request["params"][2]
					.as_array()?
					.iter()
					.filter_map(|item| item["key"].as_str())
					.collect();
				Some(format!("read {}", keys.join(" ")))
			},
			CONTINUE => Some(format!("continue {}", request["params"][1].as_str()?)),
			STOP_OPERATION => Some(format!("stop {}", request["params"][1].as_str()?)),
			_ => None,
		})
		.collect()
}

/// A node with fewer free slots than a read has items starts only the front
/// of it. Without the rest, the caller reads the keys left out as keys with
/// no value, so the client reads them under the caller's operation.
#[test]
fn a_read_the_node_starts_in_part_answers_every_item_under_the_callers_operation() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::Start { slots: 2 }]);
	let (client, mut follow) = open(&provider);

	let reply = read(&client, &[1, 2, 3]);
	let events = events_until_end(&mut follow, "op-1");

	assert_eq!(
		(reply, events, storage_reads(&provider)),
		(
			json!({"result": "started", "operationId": "op-1"}),
			vec![items("op-1", &[1, 2]), items("op-1", &[3]), done("op-1")],
			vec![keys(&[1, 2, 3]), keys(&[3])],
		),
	);
}

/// The rest of a read can again meet fewer free slots than it has items.
#[test]
fn a_rest_the_node_starts_in_part_is_read_on_until_every_item_is_answered() {
	let provider = node(vec![
		Answer::Start { slots: 2 },
		Answer::Start { slots: 2 },
		Answer::Start { slots: 2 },
	]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3, 4, 5]);
	let events = events_until_end(&mut follow, "op-1");

	assert_eq!(
		(events, storage_reads(&provider)),
		(
			vec![items("op-1", &[1, 2]), items("op-1", &[3, 4]), items("op-1", &[5]), done("op-1")],
			vec![keys(&[1, 2, 3, 4, 5]), keys(&[3, 4, 5]), keys(&[5])],
		),
	);
}

/// Other operations can take the slots a part freed before the rest is
/// started. Asking again at once would only be refused again, so the rest
/// waits for an operation to end.
#[test]
fn a_rest_the_node_has_no_slot_for_starts_once_another_operation_ends() {
	let provider =
		node(vec![Answer::Start { slots: 2 }, Answer::LimitReached, Answer::Start { slots: 2 }]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	let before_another_ends = next_event(&mut follow, QUIET_WAIT);
	let other_done = json!({"event": "operationBodyDone", "operationId": "other", "value": []});
	notification_sender(&provider)
		.unbounded_send(follow_event(other_done.clone()))
		.unwrap();
	let rest = events_until_end(&mut follow, "op-1");

	assert_eq!(
		(first, before_another_ends, rest, storage_reads(&provider)),
		(
			Some(items("op-1", &[1, 2])),
			None,
			vec![other_done, items("op-1", &[3]), done("op-1")],
			vec![keys(&[1, 2, 3]), keys(&[3]), keys(&[3])],
		),
	);
}

/// The node sends a part's reply and its first events back to back, and they
/// reach the client on different channels. Taken first, those events would go
/// out under an id the caller never heard of, so the client settles the
/// reply first however both are waiting.
#[test]
fn a_rest_whose_events_wait_beside_its_reply_is_reported_under_the_callers_operation() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::NoReply]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	let sent = wait_for_sent(&provider, |sent| sent.len() == 3);
	let rest_request: Value = serde_json::from_str(&sent[2]).unwrap();
	let node_frames = notification_sender(&provider);
	node_frames
		.unbounded_send(
			json!({
				"jsonrpc": "2.0",
				"id": rest_request["id"],
				"result": {"result": "started", "operationId": "op-2", "discardedItems": 0},
			})
			.to_string(),
		)
		.unwrap();
	node_frames.unbounded_send(follow_event(items("op-2", &[3]))).unwrap();
	node_frames.unbounded_send(follow_event(done("op-2"))).unwrap();
	// Nothing polls the follow meanwhile, so the reply and the events are all
	// waiting when it is polled next.
	std::thread::sleep(QUIET_WAIT);
	let rest = events_until_end(&mut follow, "op-1");

	assert_eq!(
		(first, rest),
		(Some(items("op-1", &[1, 2])), vec![items("op-1", &[3]), done("op-1")]),
	);
}

/// A rest the node fails to start leaves items unanswered, so the read ends
/// with an error rather than looking complete.
#[test]
fn a_rest_the_node_fails_to_start_ends_the_read_with_an_error() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::Fail]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let events = events_until_end(&mut follow, "op-1");

	assert_eq!(
		events,
		vec![
			items("op-1", &[1, 2]),
			json!({
				"event": OPERATION_ERROR,
				"operationId": "op-1",
				"error": "User error: the node failed (-32000)",
			}),
		],
	);
}

/// A part can fail after the node started it. The read ends there, under the
/// operation id the caller holds, and the client stops tracking it.
#[test]
fn a_rest_that_fails_while_running_ends_the_read_under_the_callers_operation() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::StartQuietly]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	notification_sender(&provider)
		.unbounded_send(follow_event(failure("op-2")))
		.unwrap();
	let ending = next_event(&mut follow, EVENT_WAIT);

	assert_eq!(
		(first, ending, client.with_follow(FOLLOW_ID, |state| state.is_idle())),
		(Some(items("op-1", &[1, 2])), Some(failure("op-1")), Some(true)),
	);
}

/// A node can pause a part until it is told to go on. The caller knows the part
/// as the operation it holds, so the pause is reported under that id, and the
/// caller's continue has to reach the node operation that paused.
#[test]
fn a_rest_the_node_pauses_goes_on_when_the_caller_continues_its_operation() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::StartQuietly]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	notification_sender(&provider)
		.unbounded_send(follow_event(pause("op-2")))
		.unwrap();
	let paused = next_event(&mut follow, EVENT_WAIT);
	let params = Some(raw(&json!([FOLLOW_ID, "op-1"])));
	futures::executor::block_on(client.request_raw(CONTINUE, params)).unwrap();

	assert_eq!(
		(first, paused, requests(&provider)),
		(
			Some(items("op-1", &[1, 2])),
			Some(pause("op-1")),
			vec![
				"read 0x01 0x02 0x03".to_string(),
				"read 0x03".to_string(),
				"continue op-2".to_string(),
			],
		),
	);
}

/// The caller stops the operation it holds, which by then is a part the node
/// knows under another id. What that part sent before the node stopped it is
/// dropped, since the caller has stopped the read and never heard of the id.
#[test]
fn stopping_a_read_whose_rest_runs_stops_the_rest() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::StartQuietly]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	let while_the_rest_runs = next_event(&mut follow, QUIET_WAIT);
	notification_sender(&provider)
		.unbounded_send(follow_event(items("op-2", &[3])))
		.unwrap();
	let reply = stop(&client, "op-1");
	let after_the_stop = next_event(&mut follow, QUIET_WAIT);

	assert_eq!(
		(
			first,
			while_the_rest_runs,
			reply,
			after_the_stop,
			stopped_operations(&provider),
			client.with_follow(FOLLOW_ID, |state| state.is_idle()),
		),
		(
			Some(items("op-1", &[1, 2])),
			None,
			Value::Null,
			None,
			vec!["op-2".to_string()],
			Some(true),
		),
	);
}

/// A stop that comes while the rest is on its way to the node has no node
/// operation to stop yet, so the rest is stopped once the node starts it.
#[test]
fn stopping_a_read_whose_rest_is_starting_stops_the_rest_once_started() {
	let provider = node(vec![Answer::Start { slots: 2 }, Answer::NoReply]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	let first = next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	let sent = wait_for_sent(&provider, |sent| sent.len() == 3);
	let rest_request: Value = serde_json::from_str(&sent[2]).unwrap();
	let reply = stop(&client, "op-1");
	notification_sender(&provider)
		.unbounded_send(
			json!({
				"jsonrpc": "2.0",
				"id": rest_request["id"],
				"result": {"result": "started", "operationId": "op-2", "discardedItems": 0},
			})
			.to_string(),
		)
		.unwrap();
	notification_sender(&provider)
		.unbounded_send(follow_event(items("op-2", &[3])))
		.unwrap();
	notification_sender(&provider)
		.unbounded_send(follow_event(done("op-2")))
		.unwrap();
	let after_the_stop = next_event(&mut follow, QUIET_WAIT);
	wait_for_sent(&provider, |sent| sent.len() == 4);

	assert_eq!(
		(
			first,
			reply,
			after_the_stop,
			stopped_operations(&provider),
			client.with_follow(FOLLOW_ID, |state| state.is_idle()),
		),
		(Some(items("op-1", &[1, 2])), Value::Null, None, vec!["op-2".to_string()], Some(true)),
	);
}

/// A caller can give up a stop before the node answers it. The node may have
/// stopped the part all the same, and then sends nothing more for it, so the
/// client cannot wait for the part's end to stop tracking it.
#[test]
fn a_stop_the_caller_gives_up_still_lets_the_follow_forget_the_rest() {
	let provider = node_ignoring_stops(vec![Answer::Start { slots: 2 }, Answer::StartQuietly]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	let given_up = futures::executor::block_on(async {
		let params = Some(raw(&json!([FOLLOW_ID, "op-1"])));
		let stopping = client.request_raw(STOP_OPERATION, params).fuse();
		let deadline = futures_timer::Delay::new(QUIET_WAIT).fuse();
		pin_mut!(stopping, deadline);
		futures::select! {
			_ = stopping => false,
			() = deadline => true,
		}
	});
	let after_giving_up = next_event(&mut follow, QUIET_WAIT);

	assert_eq!(
		(
			given_up,
			stopped_operations(&provider),
			after_giving_up,
			client.with_follow(FOLLOW_ID, |state| state.is_idle()),
		),
		(true, vec!["op-2".to_string()], None, Some(true)),
	);
}

/// The reply to a read and the events of its operation reach the client on
/// different tasks, so the end can be seen first. Passed on then, it would end
/// the read before the client knows items are missing.
#[test]
fn an_end_seen_before_its_reply_still_lets_the_read_go_on() {
	let provider = node(vec![Answer::NoReply, Answer::Start { slots: 2 }]);
	let (client, mut follow) = open(&provider);
	let caller = client.clone();
	let pending_read = std::thread::spawn(move || {
		futures::executor::block_on(caller.request_raw(STORAGE, read_params(&[1, 2, 3]))).unwrap()
	});
	let sent = wait_for_sent(&provider, |sent| sent.len() == 2);
	let read_request: Value = serde_json::from_str(&sent[1]).unwrap();
	let node_frames = notification_sender(&provider);
	node_frames.unbounded_send(follow_event(items("op-1", &[1, 2]))).unwrap();
	node_frames.unbounded_send(follow_event(done("op-1"))).unwrap();

	let before_the_reply =
		[next_event(&mut follow, EVENT_WAIT), next_event(&mut follow, QUIET_WAIT)];
	node_frames
		.unbounded_send(
			json!({
				"jsonrpc": "2.0",
				"id": read_request["id"],
				"result": {"result": "started", "operationId": "op-1", "discardedItems": 1},
			})
			.to_string(),
		)
		.unwrap();
	let reply: Value = serde_json::from_str(pending_read.join().unwrap().get()).unwrap();
	let after_the_reply = events_until_end(&mut follow, "op-1");

	assert_eq!(
		(before_the_reply, reply, after_the_reply, storage_reads(&provider)),
		(
			[Some(items("op-1", &[1, 2])), None],
			json!({"result": "started", "operationId": "op-1"}),
			vec![items("op-1", &[3]), done("op-1")],
			vec![keys(&[1, 2, 3]), keys(&[3])],
		),
	);
}

/// Stopping a read whose rest is still starting frees no slot: the slot comes
/// free once the node starts that rest and the client stops it. A read waiting
/// for a slot is asked again then, and not before, when the node would only
/// refuse it. Without that stop freeing the slot, the read would wait for some
/// other operation on the follow to end.
#[test]
fn a_read_waiting_for_a_slot_is_asked_again_once_an_orphaned_rest_is_stopped() {
	let provider = node(vec![
		Answer::Start { slots: 2 },
		Answer::NoReply,
		Answer::Start { slots: 2 },
		Answer::LimitReached,
		Answer::Start { slots: 2 },
	]);
	let (client, mut follow) = open(&provider);

	read(&client, &[1, 2, 3]);
	next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	read(&client, &[4, 5, 6]);
	next_event(&mut follow, EVENT_WAIT);
	next_event(&mut follow, QUIET_WAIT);
	let sent = wait_for_sent(&provider, |sent| sent.len() == 5);
	let orphaned_request: Value = serde_json::from_str(&sent[2]).unwrap();
	stop(&client, "op-1");
	let after_the_stop = next_event(&mut follow, QUIET_WAIT);
	notification_sender(&provider)
		.unbounded_send(
			json!({
				"jsonrpc": "2.0",
				"id": orphaned_request["id"],
				"result": {"result": "started", "operationId": "op-2", "discardedItems": 0},
			})
			.to_string(),
		)
		.unwrap();
	let waiting_read = events_until_end(&mut follow, "op-3");

	assert_eq!(
		(after_the_stop, waiting_read, requests(&provider)),
		(
			None,
			vec![items("op-3", &[6]), done("op-3")],
			vec![
				"read 0x01 0x02 0x03".to_string(),
				"read 0x03".to_string(),
				"read 0x04 0x05 0x06".to_string(),
				"read 0x06".to_string(),
				"stop op-2".to_string(),
				"read 0x06".to_string(),
			],
		),
	);
}

/// On a runtime with more than one thread, a part's reply and its first event
/// can both arrive after the follow looked for replies and before it takes
/// the event. The reply is settled first all the same, or the event would go
/// out under an id the caller never heard of.
#[test]
fn a_reply_that_arrives_as_its_first_event_is_taken_is_settled_first() {
	let provider = node(Vec::new());
	let (client, follow) = open(&provider);
	drop(follow);
	let (replay, replayed) = mpsc::unbounded();
	let mut state = Follow::new(replay);
	state.reads.insert(
		"op-1".to_string(),
		PartialRead { block_hash: BLOCK.to_string(), child_trie: None, part: Part::Starting },
	);
	client.follows().insert(FOLLOW_ID.to_string(), state);
	let (reply_sender, reply) = futures::channel::oneshot::channel::<()>();
	let settling = client.clone();
	let part = NextPart {
		caller_operation: "op-1".to_string(),
		block_hash: BLOCK.to_string(),
		child_trie: None,
		items: vec![json!({"key": key(3), "type": "value"})],
	};
	let start = async move {
		let _ = reply.await;
		let started =
			raw(&json!({"result": "started", "operationId": "op-2", "discardedItems": 0}));
		settling.with_follow(FOLLOW_ID, |state| state.part_started(part, Ok(started)));
		None
	};
	let mut reply_sender = Some(reply_sender);
	let node_events = futures::stream::poll_fn(move |_| {
		if let Some(reply_sender) = reply_sender.take() {
			let _ = reply_sender.send(());
		}
		Poll::Ready(Some(Ok(raw(&items("op-2", &[3])))))
	});
	let starts = FuturesUnordered::new();
	starts.push(start.boxed());
	let mut events = FollowEvents {
		node: Box::pin(node_events),
		replayed,
		starts,
		failed: VecDeque::new(),
		client: client.clone(),
		subscription: FOLLOW_ID.to_string(),
	};

	let first = futures::executor::block_on(events.next()).expect("an event").expect("no error");

	assert_eq!(serde_json::from_str::<Value>(first.get()).unwrap(), items("op-1", &[3]));
}
