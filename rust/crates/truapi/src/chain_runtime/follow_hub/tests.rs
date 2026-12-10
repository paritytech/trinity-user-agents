use std::{
	sync::mpsc::{Receiver, TryRecvError},
	thread,
};

use futures::{
	executor::block_on,
	future::{AbortHandle, abortable, join, join_all},
};
use serde_json::Value;

use super::*;
use crate::{
	chain::{Node, announce, best_event, finalized_event, method_count, serve_timed},
	test_support::{ANSWER_WAIT, ScriptedProvider, next, notification_sender, wait_until},
	time::ManualTimer,
};

const GENESIS: H256 = H256([0xab; 32]);

/// How long a test waits before it takes a request for never sent.
const SETTLE: Duration = Duration::from_millis(50);

/// The pause before the first reopen.
const REOPEN_PAUSE: Duration = Duration::from_secs(1);

type Read<T> = Result<T, RunError<HubError>>;

/// A scripted node, the hub over it and the hub's clock.
struct Served {
	node: Arc<Mutex<Node>>,
	provider: Arc<ScriptedProvider>,
	timer: Arc<ManualTimer>,
	hub: FollowHub,
	/// Keeps the hub's task alive.
	_chain: ChainRuntime,
}

/// A hub over `node`, which holds its operations until the test ends them
/// when `holds_operations`.
fn serve(mut node: Node, holds_operations: bool) -> Served {
	node.holds_operations = holds_operations;
	let (node, provider, chain, timer) = serve_timed(node);
	let hub = chain.follow_hub(GENESIS).expect("the core scope has a hub");
	Served { node, provider, timer, hub, _chain: chain }
}

impl Served {
	fn node(&self) -> std::sync::MutexGuard<'_, Node> {
		self.node.lock().unwrap()
	}

	fn deliver(&self, frames: Vec<String>) {
		let sender = notification_sender(&self.provider);
		for frame in frames {
			sender.unbounded_send(frame).unwrap();
		}
	}

	fn event(&self, event: Value) {
		announce(&self.node, &self.provider, event);
	}

	fn sent(&self, method: &str) -> usize {
		method_count(&self.provider, method)
	}

	/// One run on its own thread reading `bodies` block bodies and the
	/// values under `keys` storage keys, all at once.
	fn read(&self, at: At, bodies: usize, keys: u8) -> Running<Read<usize>> {
		let hub = self.hub.clone();
		start(async move {
			hub.run(at, |lease| async move {
				let keys = (0..keys).map(|key| vec![key]).collect();
				let (read, values) =
					join(join_all((0..bodies).map(|_| lease.body())), lease.storage(keys)).await;
				values?;
				read.into_iter().collect::<Result<Vec<_>, _>>().map(|read| read.len())
			})
			.await
		})
	}

	/// Waits until the node runs operations taking `slots`.
	fn wait_for_running(&self, slots: usize) {
		wait_until(|| self.node().running_slots() == slots, "the node runs the operations");
	}

	/// Stops the follow, then lets the pause before the reopen pass.
	fn stop_and_reopen(&self) {
		let stop = self.node().stop_follows();
		self.deliver(stop);
		let paused = || self.timer.remaining().contains(&REOPEN_PAUSE);
		wait_until(paused, "the hub pauses before it reopens");
		self.timer.advance(REOPEN_PAUSE);
	}

	/// Waits until the hub has taken every event sent so far, by making the
	/// block at `number` best.
	fn wait_for_best(&self, number: u64) {
		self.event(best_event(&self.node, number));
		let best = || block_on(self.hub.current()).is_ok_and(|heads| heads.best.number == number);
		wait_until(best, "the hub reports the best block");
	}

	/// The hashes of every unpin the hub sent, in order.
	fn unpins(&self) -> Vec<Vec<H256>> {
		let sent = self.provider.sent.lock().unwrap();
		sent.iter()
			.map(|request| serde_json::from_str::<Value>(request).unwrap())
			.filter(|request| request["method"] == "chainHead_v1_unpin")
			.map(|request| serde_json::from_value(request["params"][1].clone()).unwrap())
			.collect()
	}
}

/// A future running on its own thread, so the test can script the node and
/// the clock under it.
struct Running<T> {
	output: Receiver<Option<T>>,
	abort: AbortHandle,
}

fn start<T: Send + 'static>(future: impl Future<Output = T> + Send + 'static) -> Running<T> {
	let (future, abort) = abortable(future);
	let (sender, output) = std::sync::mpsc::channel();
	thread::spawn(move || {
		let _ = sender.send(block_on(future).ok());
	});
	Running { output, abort }
}

impl<T> Running<T> {
	fn finish(self) -> T {
		let output = self.output.recv_timeout(ANSWER_WAIT).expect("the future finishes");
		output.expect("the future was not dropped")
	}

	fn is_running(&self) -> bool {
		matches!(self.output.try_recv(), Err(TryRecvError::Empty))
	}
}

#[test]
fn a_burst_of_reads_never_runs_more_than_twelve_operations() {
	let served = serve(Node::new(1, 1), true);
	let burst = served.read(At::Best, 30, 0);

	let read = loop {
		if let Ok(read) = burst.output.try_recv() {
			break read;
		}
		let ended = served.node().end_operations();
		served.deliver(ended);
		thread::sleep(Duration::from_millis(5));
	};

	assert_eq!(read, Some(Ok(30)));
	assert_eq!(served.node().most_running, 12);
}

#[test]
fn each_storage_key_takes_a_slot() {
	let served = serve(Node::new(1, 1), true);
	let _eight_bodies = served.read(At::Best, 8, 0);
	served.wait_for_running(8);
	let _five_keys = served.read(At::Best, 0, 5);

	thread::sleep(SETTLE);
	let started_in_four_slots = served.sent("chainHead_v1_storage");
	let ended = served.node().end_operations();
	served.deliver(ended);

	assert_eq!(started_in_four_slots, 0);
	served.wait_for_running(5);
}

#[test]
fn a_read_reruns_once_after_a_stop() {
	let served = serve(Node::new(1, 1), true);
	let read = served.read(At::Best, 1, 0);
	served.wait_for_running(1);

	served.stop_and_reopen();
	served.wait_for_running(1);
	let ended = served.node().end_operations();
	served.deliver(ended);

	assert_eq!(read.finish(), Ok(1));
	assert_eq!(served.sent("chainHead_v1_body"), 2);
}

#[test]
fn a_second_stop_fails_the_run() {
	let served = serve(Node::new(1, 1), true);
	let read = served.read(At::Best, 1, 0);
	served.wait_for_running(1);

	served.stop_and_reopen();
	served.wait_for_running(1);
	served.stop_and_reopen();

	assert_eq!(read.finish(), Err(RunError::Hub(HubError::Stopped)));
	assert_eq!(served.sent("chainHead_v1_body"), 2);
}

#[test]
fn the_deadline_ends_a_run_that_waits_on_an_attempt() {
	let served = serve(Node::new(1, 1), true);
	let read = served.read(At::Best, 1, 0);
	served.wait_for_running(1);

	served.timer.advance(DEADLINE);

	assert_eq!(read.finish(), Err(RunError::Hub(HubError::Deadline)));
}

#[test]
fn a_block_is_unpinned_ten_seconds_after_it_is_finalized_past() {
	let served = serve(Node::new(1, 3), false);
	let first = served.node().block(1).hash;
	block_on(served.hub.current()).unwrap();

	served.event(finalized_event(&served.node, 2));
	served.wait_for_best(2);
	served.timer.advance(Duration::from_secs(9));
	served.wait_for_best(3);
	thread::sleep(SETTLE);
	let unpinned_early = served.unpins();
	served.timer.advance(Duration::from_secs(1));
	served.wait_for_best(2);

	assert_eq!(unpinned_early, Vec::<Vec<H256>>::new());
	wait_until(|| served.unpins() == [[first]], "the hub unpins the block");
}

#[test]
fn a_leased_block_is_not_unpinned() {
	let served = serve(Node::new(1, 3), true);
	let first = served.node().block(1).hash;
	let read = served.read(At::Finalized, 1, 0);
	served.wait_for_running(1);

	served.event(finalized_event(&served.node, 2));
	served.wait_for_best(2);
	served.timer.advance(Duration::from_secs(10));
	served.wait_for_best(3);
	thread::sleep(SETTLE);
	let unpinned_while_leased = served.unpins();
	let ended = served.node().end_operations();
	served.deliver(ended);
	read.finish().unwrap();
	block_on(served.hub.current()).unwrap();
	served.wait_for_best(2);

	assert_eq!(unpinned_while_leased, Vec::<Vec<H256>>::new());
	wait_until(|| served.unpins() == [[first]], "the hub unpins the released block");
}

#[test]
fn a_waiting_block_is_unknown_once_its_height_is_finalized() {
	let served = serve(Node::new(1, 2), false);
	let never_reported = At::Block(HashAndNumber { hash: H256([7; 32]), number: 2 });
	let read = served.read(never_reported, 1, 0);

	thread::sleep(SETTLE);
	let waited = read.is_running();
	served.event(finalized_event(&served.node, 2));

	assert!(waited, "a block above the finalized one may still be reported");
	assert_eq!(read.finish(), Err(RunError::Hub(HubError::UnknownBlock)));
}

#[test]
fn a_block_below_a_new_follow_is_unknown_at_once() {
	let served = serve(Node::new(3, 5), false);
	let below = At::Block(served.node().block(2));

	let read = served.read(below, 1, 0);

	assert_eq!(read.finish(), Err(RunError::Hub(HubError::UnknownBlock)));
	assert_eq!(served.sent("chainHead_v1_body"), 0);
}

#[test]
fn a_block_below_the_last_follow_is_unknown_while_the_follow_is_down() {
	let served = serve(Node::new(3, 5), false);
	block_on(served.hub.current()).unwrap();
	let stop = served.node().stop_follows();
	served.deliver(stop);
	let paused = || served.timer.remaining().contains(&REOPEN_PAUSE);
	wait_until(paused, "the hub pauses before it reopens");

	let below = served.read(At::Block(served.node().block(2)), 1, 0);
	let above = served.read(At::Block(served.node().block(4)), 1, 0);

	assert_eq!(below.finish(), Err(RunError::Hub(HubError::UnknownBlock)));
	thread::sleep(SETTLE);
	assert!(above.is_running(), "a block above the last finalized one may still be reported");
}

#[test]
fn an_abandoned_read_is_stopped_and_frees_its_slot_once_the_node_answers() {
	let mut node = Node::new(1, 1);
	node.holds_stops = true;
	let served = serve(node, true);
	let abandoned = served.read(At::Best, 12, 0);
	served.wait_for_running(12);

	abandoned.abort.abort();
	wait_until(|| served.sent("chainHead_v1_stopOperation") == 12, "the hub stops each read");
	let _waiting = served.read(At::Best, 1, 0);
	thread::sleep(SETTLE);
	let started_before_the_answers = served.sent("chainHead_v1_body");
	let answers = served.node().answer_stops();
	served.deliver(answers);

	assert_eq!(started_before_the_answers, 12);
	wait_until(|| served.sent("chainHead_v1_body") == 13, "the freed slot is taken");
}

#[test]
fn heads_keep_coming_across_a_stop() {
	let served = serve(Node::new(1, 3), false);
	let mut finalized = served.hub.heads(WatchedHead::Finalized);
	block_on(served.hub.current()).unwrap();

	served.event(finalized_event(&served.node, 2));
	served.stop_and_reopen();

	let heads = [(); 3].map(|()| next(&mut finalized).map(|head| head.number));
	assert_eq!(heads, [Some(1), Some(2), Some(2)]);
}
