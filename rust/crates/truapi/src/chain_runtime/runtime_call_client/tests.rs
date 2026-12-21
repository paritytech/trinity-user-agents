use core::time::Duration;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures::{
	FutureExt, StreamExt,
	future::{AbortHandle, Abortable},
	pin_mut,
};

use super::*;
use crate::{
	Spawner,
	chain_runtime::RuntimeChainProvider,
	test_support::{ScriptedProvider, extract_id, notification_sender, wait_for_sent},
};

const FOLLOW: &str = "FOLLOW";

/// A node whose follows are all `FOLLOW`, whose blocks share one runtime, and
/// which leaves the first `chainHead_v1_call` unanswered and starts the rest.
fn node() -> ScriptedProvider {
	let calls = AtomicUsize::new(0);
	ScriptedProvider::with_frames(move |request| {
		let id = extract_id(request).unwrap();
		let reply = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
		let result = match serde_json::from_str::<Value>(request).unwrap()["method"].as_str() {
			Some("chainHead_v1_follow") => json!(FOLLOW),
			Some("chainHead_v1_storage") => {
				let event = |result: Value| {
					let params = json!({"subscription": FOLLOW, "result": result});
					json!({"jsonrpc": "2.0", "method": "chainHead_v1_followEvent", "params": params})
						.to_string()
				};
				let hash = format!("0x{}", hex::encode([0xc1; 32]));
				return vec![
					reply(json!({"result": "started", "operationId": "code"})),
					event(json!({
						"event": "operationStorageItems",
						"operationId": "code",
						"items": [{"key": CODE_KEY, "hash": hash}],
					})),
					event(json!({"event": "operationStorageDone", "operationId": "code"})),
				];
			},
			Some("chainHead_v1_call") if calls.fetch_add(1, Ordering::SeqCst) > 0 => {
				json!({"result": "started", "operationId": "download"})
			},
			_ => return Vec::new(),
		};
		vec![reply(result)]
	})
}

fn metadata_call() -> Option<Box<RawValue>> {
	let block = format!("0x{}", hex::encode([0x11; 32]));
	raw(&json!([FOLLOW, block, "Metadata_metadata_at_version", "0x0f000000"])).ok()
}

fn within_five_seconds<T>(future: impl Future<Output = T>) -> Option<T> {
	futures::executor::block_on(async {
		let future = future.fuse();
		let deadline = futures_timer::Delay::new(Duration::from_secs(5)).fuse();
		pin_mut!(future, deadline);
		futures::select! {
			output = future => Some(output),
			() = deadline => None,
		}
	})
}

/// The node can end other operations on a follow while a download reply is
/// on its way. Those ends are kept only until no reply is left, counting a
/// reply whose caller went away, so a follow does not collect them for as
/// long as it lives.
#[test]
fn a_follow_keeps_no_operation_ends_once_no_download_reply_is_pending() {
	let provider = node();
	let connection = futures::executor::block_on(provider.connect(vec![0xab; 32])).unwrap();
	let client = RuntimeCallClient::new(
		HostRpcClient::new(connection, Spawner::for_test()),
		vec![0xab; 32],
		RuntimeCallCache::default(),
	);
	let follow_params = raw(&json!([true])).ok();
	let mut follow = futures::executor::block_on(client.subscribe_raw(
		"chainHead_v1_follow",
		follow_params,
		"chainHead_v1_unfollow",
	))
	.unwrap();
	// The follow's events run the read of the runtime code hash, and its
	// caller sees none of that operation.
	let (reported, events) = std::sync::mpsc::channel();
	std::thread::spawn(move || {
		futures::executor::block_on(async {
			while let Some(Ok(event)) = follow.stream.next().await {
				if reported.send(event.get().to_string()).is_err() {
					return;
				}
			}
		})
	});
	let caller = client.clone();
	let (abort, registration) = AbortHandle::new_pair();
	let dropped_call = std::thread::spawn(move || {
		let call = caller.request_raw("chainHead_v1_call", metadata_call());
		futures::executor::block_on(Abortable::new(call, registration))
	});
	wait_for_sent(&provider, |sent| {
		sent.iter().any(|request| request.contains("chainHead_v1_call"))
	});
	let other_operation_done = json!({
		"jsonrpc": "2.0",
		"method": "chainHead_v1_followEvent",
		"params": {"subscription": FOLLOW, "result": {
			"event": "operationCallDone",
			"operationId": "other",
			"output": "0x00",
		}},
	});
	notification_sender(&provider)
		.unbounded_send(other_operation_done.to_string())
		.unwrap();
	let event = events.recv_timeout(Duration::from_secs(5)).expect("the follow reports an event");
	assert!(event.contains(r#""operationId":"other""#), "{event}");
	abort.abort();
	for _ in 0..500 {
		if dropped_call.is_finished() {
			break;
		}
		std::thread::sleep(Duration::from_millis(10));
	}

	within_five_seconds(client.request_raw("chainHead_v1_call", metadata_call()))
		.expect("the node starts the download")
		.unwrap();

	assert_eq!(client.with_follow(FOLLOW, |state| state.early_ends.len()), Some(0));
}

/// The reply that names a code hash read's operation can land while the
/// follow's events are being polled, together with the operation's first
/// event. The follow's caller still sees none of the operation.
#[test]
fn a_code_hash_reply_landing_with_its_first_event_stays_hidden() {
	let provider = node();
	let connection = futures::executor::block_on(provider.connect(vec![0xab; 32])).unwrap();
	let client = RuntimeCallClient::new(
		HostRpcClient::new(connection, Spawner::for_test()),
		vec![0xab; 32],
		RuntimeCallCache::default(),
	);
	let (reply, replied) = oneshot::channel::<String>();
	let (hash, read) = oneshot::channel();
	let (code_hash_reads, asked) = mpsc::unbounded();
	let started = replied.map(Result::ok).boxed();
	code_hash_reads.unbounded_send(CodeHashRead { started, hash }).ok().unwrap();
	let event = |result: Value| Ok(RawValue::from_string(result.to_string()).unwrap());
	let mut events = vec![
		event(json!({"event": "operationCallDone", "operationId": "other", "output": "0x00"})),
		event(json!({"event": "operationStorageDone", "operationId": "code"})),
		event(json!({
			"event": "operationStorageItems",
			"operationId": "code",
			"items": [{"key": CODE_KEY, "hash": "0xc1"}],
		})),
	];
	let mut reply = Some(reply);
	let node = futures::stream::poll_fn(move |_| {
		if let Some(reply) = reply.take() {
			reply.send("code".to_string()).unwrap();
		}
		Poll::Ready(events.pop())
	});
	let (_answers, cached) = mpsc::unbounded();
	let mut follow = FollowEvents {
		node: Box::pin(node),
		cached,
		client,
		subscription: FOLLOW.to_string(),
		code_hash_reads: CodeHashReads {
			asked,
			starting: FuturesUnordered::new(),
			running: HashMap::new(),
		},
	};

	let first = futures::executor::block_on(follow.next()).unwrap().unwrap();

	assert!(first.get().contains(r#""operationId":"other""#), "{first}");
	assert_eq!(futures::executor::block_on(read), Ok(vec![0xc1]));
}
