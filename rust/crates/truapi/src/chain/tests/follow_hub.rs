//! The follow hub over the scripted node, and the readers that go through it.

use core::{
	sync::atomic::{AtomicBool, AtomicUsize, Ordering},
	time::Duration,
};
use std::{
	sync::{Arc, Mutex},
	thread,
};

use futures::{FutureExt, StreamExt, executor::block_on, future::join_all};
use serde_json::{Value, json};

use super::{
	BlockBackend, ChainHeads, DispatchOutcome, GENESIS, Node, TxSubmitter, TxValidator, WatchEvent,
	WatchedHead, extrinsic, method_count, serve,
};
use crate::{
	Spawner,
	chain_runtime::{
		At, ChainRuntime, HubError, Lease, RunError, RuntimeChainProvider, RuntimeFailure,
	},
	host_internal::extrinsic::tests::system_events,
	platform::JsonRpcConnection,
	test_support::{ANSWER_WAIT, ScriptedProvider, finish, next, notification_sender, wait_until},
	time::ManualTimer,
};

type Served = (Arc<Mutex<Node>>, Arc<ScriptedProvider>, ChainRuntime, Arc<ManualTimer>);

/// [`serve`] on a clock the test moves.
fn serve_timed(node: Node) -> Served {
	let (node, provider, chain) = serve(node);
	let timer = Arc::new(ManualTimer::default());
	(node, provider, chain.with_timer(timer.clone()), timer)
}

fn announce(node: &Mutex<Node>, provider: &ScriptedProvider, event: &Value) {
	for frame in node.lock().unwrap().on_every_follow(event) {
		notification_sender(provider).unbounded_send(frame).unwrap();
	}
}

/// Ends the runs still waiting when it drops, so a failing test joins its
/// threads instead of hanging.
struct EndRuns<'a>(&'a ManualTimer);

impl Drop for EndRuns<'_> {
	fn drop(&mut self) {
		self.0.advance(Duration::from_secs(120));
	}
}

/// Lets the hub open its next follow once it pauses before doing so.
fn end_reopen_pause(timer: &ManualTimer) {
	let pause = Duration::from_secs(1);
	wait_until(|| timer.remaining().contains(&pause), "the hub pauses before reopening");
	timer.advance(pause);
}

/// Lets the hub settle, then act on a minute passing.
fn pass_time_unread(timer: &ManualTimer) {
	thread::sleep(Duration::from_millis(50));
	timer.advance(Duration::from_secs(60));
	thread::sleep(Duration::from_millis(50));
}

/// The result of a run on another thread, which has to end by itself.
fn joined<T>(run: thread::ScopedJoinHandle<'_, T>) -> T {
	wait_until(|| run.is_finished(), "the run ends");
	run.join().unwrap()
}

/// The requests for `method` the node received, parsed.
fn requests(provider: &ScriptedProvider, method: &str) -> Vec<Value> {
	let sent = provider.sent.lock().unwrap();
	let parsed = sent.iter().map(|request| serde_json::from_str::<Value>(request).unwrap());
	parsed.filter(|request| request["method"] == method).collect()
}

#[test]
fn a_stop_reruns_the_operation_on_a_new_follow_and_keeps_heads_open() {
	let node = Node::new(3, 5);
	let (third, best) = (node.block(3), node.block(5));
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	let mut finalized = hub.heads(WatchedHead::Finalized);
	let (attempts, stopped) = (AtomicUsize::new(0), AtomicBool::new(false));

	let read = thread::scope(|scope| {
		let op = |lease: Lease| {
			let first = attempts.fetch_add(1, Ordering::SeqCst) == 0;
			let (node, provider, stopped) = (&node, &provider, &stopped);
			async move {
				if first {
					announce(node, provider, &json!({"event": "stop"}));
					wait_until(|| hub.block_number(best.hash).is_none(), "the hub stops");
					stopped.store(true, Ordering::SeqCst);
				}
				lease.body().await.map(|_| lease.block())
			}
		};
		let _end = EndRuns(&timer);
		let run = scope.spawn(move || block_on(hub.run(At::Best, op)));
		wait_until(|| stopped.load(Ordering::SeqCst), "the first attempt sees the stop");
		end_reopen_pause(&timer);
		joined(run)
	});

	assert_eq!(read.unwrap(), best);
	assert_eq!(attempts.load(Ordering::SeqCst), 2);
	assert_eq!(method_count(&provider, "chainHead_v1_follow"), 2);
	assert_eq!([next(&mut finalized), next(&mut finalized)], [Some(third), Some(third)]);
}

#[test]
fn a_stop_while_a_run_waits_for_its_block_moves_the_wait_to_the_new_follow() {
	let mut node = Node::new(3, 6);
	node.best = 5;
	let sixth = node.block(6);
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	block_on(hub.current()).unwrap();

	let read = thread::scope(|scope| {
		let _end = EndRuns(&timer);
		let op = |lease: Lease| async move { Ok::<_, HubError>(lease.block()) };
		let run = scope.spawn(move || block_on(hub.run(At::Hash(sixth.hash), op)));
		let deadline = Duration::from_secs(30);
		wait_until(|| timer.remaining().contains(&deadline), "the run waits for block 6");
		node.lock().unwrap().best = 6;
		announce(&node, &provider, &json!({"event": "stop"}));
		end_reopen_pause(&timer);
		joined(run)
	});

	assert_eq!(read.unwrap(), sixth);
}

/// Why a read fails on a node that answers every storage request with
/// `answer`, and how many follows it opened.
fn read_answered(answer: Value) -> (RunError<HubError>, usize) {
	let mut node = Node::new(3, 5);
	node.storage_answer = Some(answer);
	let (_node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();

	thread::scope(|scope| {
		let op = |lease: Lease| async move { lease.storage(vec![vec![1]]).await };
		let _end = EndRuns(&timer);
		let run = scope.spawn(move || block_on(hub.run(At::Best, op)));
		let pause = Duration::from_secs(1);
		wait_until(
			|| run.is_finished() || timer.remaining().contains(&pause),
			"the read ends or the hub pauses before reopening",
		);
		if !run.is_finished() {
			timer.advance(pause);
		}
		let error = joined(run).unwrap_err();
		// Counted while the hub still pauses before its third follow.
		(error, method_count(&provider, "chainHead_v1_follow"))
	})
}

#[test]
fn an_answer_that_means_the_follow_is_stale_reruns_the_read_once_on_a_new_one() {
	let stale = [
		json!({"result": {"result": "limitReached"}}),
		// The node read fewer keys than it was given.
		json!({"result": {"result": "started", "operationId": "1", "discardedItems": 1}}),
		json!({"error": {"code": -32801, "message": "Invalid block hash"}}),
	];
	for answer in stale {
		let (error, follows) = read_answered(answer.clone());
		assert!(matches!(error, RunError::Op(HubError::Stopped)), "{answer}: {error:?}");
		assert_eq!(follows, 2, "{answer}");
	}

	// Another error fails its read alone, whatever its message holds.
	let (error, follows) =
		read_answered(json!({"error": {"code": -32603, "message": "not -32801"}}));
	assert!(matches!(error, RunError::Op(HubError::Failed(_))), "{error:?}");
	assert_eq!(follows, 1);
}

#[test]
fn an_operation_the_node_pauses_fails_its_read_and_is_stopped_on_the_node() {
	let mut node = Node::new(3, 5);
	node.storage_answer = Some(json!({"result": {"result": "started", "operationId": "paused"}}));
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();

	let read = thread::scope(|scope| {
		let _end = EndRuns(&timer);
		let op = |lease: Lease| async move { lease.storage(vec![vec![1]]).await };
		let run = scope.spawn(move || block_on(hub.run(At::Best, op)));
		wait_until(|| method_count(&provider, "chainHead_v1_storage") == 1, "the read starts");
		let paused = json!({"event": "operationWaitingForContinue", "operationId": "paused"});
		announce(&node, &provider, &paused);
		joined(run)
	});

	assert!(matches!(read, Err(RunError::Op(HubError::Failed(_)))), "{read:?}");
	let stops = || requests(&provider, "chainHead_v1_stopOperation");
	wait_until(|| stops().len() == 1, "the operation is stopped");
	assert_eq!(stops()[0]["params"][1], "paused");
}

#[test]
fn a_lost_connection_ends_the_heads_and_the_next_read_opens_a_new_follow() {
	let (_node, provider, chain, timer) = serve_timed(Node::new(3, 3));
	let mut events = block_on(chain.head_events(GENESIS)).unwrap();
	assert!(matches!(next(&mut events), Some(Ok(_))));
	assert!(matches!(next(&mut events), Some(Ok(_))));

	provider.sender.lock().unwrap().take();
	assert!(next(&mut events).is_none());

	// Nothing reads, so nothing opens a follow however long it takes.
	pass_time_unread(&timer);
	assert_eq!(method_count(&provider, "chainHead_v1_follow"), 1);
	assert_eq!(finish(ANSWER_WAIT, chain.finalized_block(GENESIS)).unwrap().number, 3);
	assert_eq!(method_count(&provider, "chainHead_v1_follow"), 2);
}

/// A provider that reaches no chain, counting the attempts.
#[derive(Default)]
struct Unreachable(AtomicUsize);

#[async_trait::async_trait]
impl RuntimeChainProvider for Unreachable {
	async fn connect(&self, _: Vec<u8>) -> Result<Arc<dyn JsonRpcConnection>, RuntimeFailure> {
		self.0.fetch_add(1, Ordering::SeqCst);
		Err(RuntimeFailure::unavailable("remote_chain_connect"))
	}
}

#[test]
fn a_chain_that_cannot_be_reached_is_tried_only_when_something_reads() {
	let provider = Arc::new(Unreachable::default());
	let timer = Arc::new(ManualTimer::default());
	let chain =
		ChainRuntime::new(provider.clone(), Spawner::for_test()).with_timer(timer.clone());
	let hub = block_on(chain.follow_hub(GENESIS)).unwrap();

	for attempt in 1..=3 {
		assert_eq!(finish(ANSWER_WAIT, hub.current()), Err(HubError::Stopped));
		assert!(finish(ANSWER_WAIT, hub.heads(WatchedHead::Best).next()).is_none());
		pass_time_unread(&timer);
		assert_eq!(provider.0.load(Ordering::SeqCst), 2 * attempt);
	}
}

#[test]
fn a_block_stays_pinned_while_leased_and_a_deadline_past_finality() {
	let mut node = Node::new(3, 7);
	node.best = 5;
	node.replayed_finalized = 1;
	let [second, third, fifth, sixth] = [2, 3, 5, 6].map(|number| node.block(number));
	let finalizes_fourth = node.head_event(WatchedHead::Finalized, 4);
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	let unpinned = |block: super::HashAndNumber| {
		let hash = json!(block.hash);
		requests(&provider, "chainHead_v1_unpin").iter().any(|unpin| unpin["params"][1][0] == hash)
	};

	// Only the newest `initialized` block stays pinned.
	block_on(hub.current()).unwrap();
	wait_until(|| unpinned(second), "the older initialized block is unpinned");
	assert_eq!(hub.finalized_hash(2), Some(second.hash));

	announce(&node, &provider, &finalizes_fourth);
	wait_until(|| block_on(hub.current()).unwrap().finalized.number == 4, "block 4 finalizes");
	timer.advance(Duration::from_secs(10));
	let (leased, release) = (AtomicBool::new(false), AtomicBool::new(false));
	thread::scope(|scope| {
		let _end = EndRuns(&timer);
		let hold = |lease: Lease| {
			let (leased, release) = (&leased, &release);
			async move {
				leased.store(true, Ordering::SeqCst);
				wait_until(|| release.load(Ordering::SeqCst), "the test releases the lease");
				Ok::<_, HubError>(lease.block())
			}
		};
		let held = scope.spawn(move || block_on(hub.run(At::Hash(third.hash), hold)));
		wait_until(|| leased.load(Ordering::SeqCst), "block 3 is leased");
		// A lease on a hash the follow has not reported waits for it.
		let waiting = scope.spawn(|| {
			block_on(hub.run(At::Hash(sixth.hash), |lease| async move {
				Ok::<_, HubError>(lease.block())
			}))
		});
		timer.advance(Duration::from_secs(20));
		thread::sleep(Duration::from_millis(50));
		assert!(!waiting.is_finished());
		let new_block = json!({
			"event": "newBlock", "blockHash": sixth.hash,
			"parentBlockHash": fifth.hash, "newRuntime": null
		});
		announce(&node, &provider, &new_block);
		assert_eq!(waiting.join().unwrap().unwrap(), sixth);

		// Block 3 was finalized past a deadline ago, and its lease keeps it.
		thread::sleep(Duration::from_millis(50));
		assert!(!unpinned(third));
		release.store(true, Ordering::SeqCst);
		assert_eq!(held.join().unwrap().unwrap(), third);
	});
	wait_until(|| unpinned(third), "block 3 is unpinned once released");

	let gone = hub.run(At::Hash(third.hash), |_| async { Ok::<_, HubError>(()) });
	let gone = finish(ANSWER_WAIT, gone);
	assert!(matches!(gone, Err(RunError::Hub(HubError::UnknownBlock))), "{gone:?}");
}

#[test]
fn a_block_of_a_stopped_follow_the_new_one_never_reports_is_unknown_at_once() {
	let node = Node::new(3, 5);
	let (third, fifth) = (node.block(3), node.block(5));
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	assert_eq!(block_on(hub.finalized()).unwrap(), third);

	node.lock().unwrap().finalized = 5;
	announce(&node, &provider, &json!({"event": "stop"}));
	end_reopen_pause(&timer);
	wait_until(|| hub.finalized_hash(5) == Some(fifth.hash), "the new follow opens at block 5");

	// The clock stands still, so only a lease that fails at once ends the run.
	let gone = hub.run(At::Hash(third.hash), |_| async { Ok::<_, HubError>(()) });
	let gone = finish(ANSWER_WAIT, gone);
	assert!(matches!(gone, Err(RunError::Hub(HubError::UnknownBlock))), "{gone:?}");
}

#[test]
fn operations_stay_within_the_limit_until_the_node_is_told_to_stop_them() {
	let mut node = Node::new(3, 5);
	node.unfinished_calls = true;
	let (_node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	let calls = || method_count(&provider, "chainHead_v1_call");

	// A read of more keys than the limit is split into operations within it.
	let keys: Vec<Vec<u8>> = (0..30).map(|key| vec![key]).collect();
	let read = |lease: Lease| {
		let keys = keys.clone();
		async move { lease.storage(keys).await }
	};
	assert_eq!(finish(ANSWER_WAIT, hub.run(At::Best, read)).unwrap(), vec![None; 30]);
	let sizes: Vec<usize> = requests(&provider, "chainHead_v1_storage")
		.iter()
		.map(|request| request["params"][2].as_array().unwrap().len())
		.collect();
	assert_eq!(sizes, [12, 12, 6]);

	// A read dropped before its operation started still has it stopped.
	let dropped = hub.run(At::Best, |lease| async move {
		let _ = lease.call("Core_version", &[]).now_or_never();
		Ok::<_, HubError>(())
	});
	finish(ANSWER_WAIT, dropped).unwrap();
	let stopped = || method_count(&provider, "chainHead_v1_stopOperation");
	wait_until(|| stopped() == 1, "the operation is stopped");

	let fill_the_limit = |lease: Lease| async move {
		let calls = (0..12).map(|_| lease.call("Core_version", &[]));
		join_all(calls).await.into_iter().collect::<Result<Vec<_>, _>>()
	};
	thread::scope(|scope| {
		let _end = EndRuns(&timer);
		let first = scope.spawn(|| block_on(hub.run(At::Best, fill_the_limit)));
		wait_until(|| calls() == 13, "the first run's calls fill the limit");
		timer.advance(Duration::from_secs(10));
		let second = scope.spawn(|| block_on(hub.run(At::Best, fill_the_limit)));
		thread::sleep(Duration::from_millis(50));
		assert_eq!(calls(), 13);

		// Each run ends at its deadline, which stops what it left running.
		for (run, calls_by_then) in [(first, 13), (second, 25)] {
			wait_until(|| calls() == calls_by_then, "the run's calls start");
			timer.advance(Duration::from_secs(20));
			let ended = run.join().unwrap();
			assert!(matches!(ended, Err(RunError::Hub(HubError::Deadline))), "{ended:?}");
		}
	});
	wait_until(|| stopped() == 25, "every operation is stopped");
	// A call takes a slot only after the node was told to stop the one before.
	let mut running = 0;
	for request in provider.sent.lock().unwrap().iter() {
		running += usize::from(request.contains("chainHead_v1_call"));
		running -= usize::from(request.contains("chainHead_v1_stopOperation"));
		assert!(running <= 12, "{running} operations ran at once");
	}
}

#[test]
fn an_event_that_crosses_a_stop_leaves_no_operation_behind() {
	let mut node = Node::new(3, 5);
	(node.unfinished_calls, node.unanswered_stops) = (true, true);
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	let dropped = hub.run(At::Best, |lease| async move {
		for _ in 0..5 {
			let _ = lease.call("Core_version", &[]).now_or_never();
		}
		Ok::<_, HubError>(())
	});
	finish(ANSWER_WAIT, dropped).unwrap();
	let stops = || method_count(&provider, "chainHead_v1_stopOperation");
	wait_until(|| stops() == 5, "every operation is stopped");

	for operation in 1..=5 {
		let id = format!("operation-{operation}");
		let done = json!({"event": "operationCallDone", "operationId": id, "output": "0x"});
		announce(&node, &provider, &done);
	}
	wait_until(|| hub.operations() == 5, "the events arrive");
	// The node has answered a stop once the wait for its reply ends.
	timer.advance(Duration::from_secs(30));
	wait_until(|| hub.operations() == 0, "the operations are forgotten");
}

#[test]
fn readers_wait_a_bounded_time_for_the_first_block_and_only_best_readers_for_best() {
	let mut node = Node::new(3, 3);
	node.silent_follows = true;
	let third = node.block(3);
	let names_best = node.head_event(WatchedHead::Best, 3);
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = &block_on(chain.follow_hub(GENESIS)).unwrap();
	let wait = Duration::from_secs(120);

	thread::scope(|scope| {
		let _end = EndRuns(&timer);
		let unheard = scope.spawn(|| block_on(hub.current()));
		wait_until(|| timer.remaining().contains(&wait), "the read waits for the first block");
		timer.advance(wait);
		assert_eq!(joined(unheard), Err(HubError::Deadline));

		let heads = scope.spawn(|| block_on(hub.current()));
		let finalized = json!([third.hash]);
		let initialized = json!({"event": "initialized", "finalizedBlockHashes": finalized});
		announce(&node, &provider, &initialized);
		wait_until(|| hub.finalized_hash(3).is_some(), "the hub hears of the finalized block");
		assert_eq!(finish(ANSWER_WAIT, chain.block_hash(GENESIS, 3)).unwrap(), Some(third.hash));
		assert_eq!(finish(ANSWER_WAIT, chain.finalized_block(GENESIS)).unwrap(), third);
		assert!(!heads.is_finished());
		announce(&node, &provider, &names_best);
		assert_eq!(joined(heads).unwrap().best, third);
	});
}

#[test]
fn a_block_the_follow_pins_is_read_without_the_legacy_methods() {
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.bodies
		.insert(at.hash, vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()]);
	node.events
		.insert(at.hash, system_events(&[(0, "ExtrinsicSuccess"), (1, "ExtrinsicFailed")]));
	let (_node, provider, chain) = serve(node);

	let number = block_on(chain.block_number(GENESIS, at.hash)).unwrap();
	let hashes = block_on(chain.extrinsic_hashes(GENESIS, at.hash)).unwrap();
	let outcome = block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).unwrap();

	assert_eq!(number, Some(4));
	assert_eq!(hashes, Some(vec![extrinsic(1).hash(), extrinsic(2).hash()]));
	assert_eq!(outcome, Some(DispatchOutcome::Succeeded));
	for legacy in ["chain_getHeader", "chain_getBlock", "state_getStorage"] {
		assert_eq!(method_count(&provider, legacy), 0, "{legacy}");
	}
}

#[test]
fn block_hash_takes_finalized_blocks_from_the_follow() {
	// A light client answers null for every height, which above finality is no block.
	let mut node = Node::new(3, 5);
	node.unservable_heights.extend([4, 5]);
	let fourth = node.block(4).hash;
	let finalizes_fourth = node.head_event(WatchedHead::Finalized, 4);
	let (node, provider, chain) = serve(node);

	assert_eq!(block_on(chain.block_hash(GENESIS, 5)).unwrap(), None);
	announce(&node, &provider, &finalizes_fourth);
	let finalized = || block_on(chain.heads(GENESIS)).unwrap().finalized.number;
	wait_until(|| finalized() == 4, "block 4 finalizes");

	assert_eq!(block_on(chain.block_hash(GENESIS, 4)).unwrap(), Some(fourth));
}

#[test]
fn the_core_holds_two_follows_whatever_it_reads() {
	// A light client allows two follows per connection: the hub's and the
	// Subxt client's. A third fails whichever read opens it.
	let mut node = Node::new(3, 5);
	let at = node.block(4);
	node.watch_events = vec![json!({"event": "invalid", "error": "scripted invalid"})];
	let (_node, provider, chain) = serve(node);

	block_on(chain.heads(GENESIS)).unwrap();
	let _heads = block_on(chain.head_events(GENESIS)).unwrap();
	block_on(chain.validate(GENESIS, &extrinsic(1))).unwrap();
	block_on(chain.block_hash(GENESIS, 4)).unwrap();
	block_on(chain.extrinsic_hashes(GENESIS, at.hash)).unwrap();
	block_on(chain.dispatch_outcome(GENESIS, at, extrinsic(1).hash())).unwrap();
	let _: Vec<WatchEvent> =
		block_on(block_on(chain.submit_and_watch(GENESIS, &extrinsic(1))).unwrap().collect());

	assert_eq!(method_count(&provider, "chainHead_v1_follow"), 2);
}
