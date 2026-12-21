//! [`WatchedStorage`] for `ChainRuntime`, against the scripted node.

use std::sync::{
	Arc, Mutex,
	mpsc::{Receiver, channel},
};

use futures::{StreamExt, executor::block_on, stream::BoxStream};

use super::{GENESIS, Node, TIMEOUT, method_count, serve};
use crate::{
	chain::{ChainHeads, RawStorageChanges, WatchedHead, WatchedStorage},
	chain_runtime::{ChainRuntime, RuntimeFailure},
	test_support::{
		ScriptedProvider, later_notification_sender, notification_sender, wait_for_sent,
	},
};

const WATCHED: &[u8] = b"watched";
const OTHER: &[u8] = b"other";
/// The methods the reads of a block the hub does not pin use.
const LEGACY: [&str; 3] = ["state_queryStorageAt", "state_subscribeStorage", "state_call"];

type ReceivedRawChanges = Receiver<Result<RawStorageChanges, RuntimeFailure>>;

/// Polls `changes` on a thread, since the node only announces heads after the
/// subscriptions are open, and hands each item over as it arrives.
fn forward_on_thread(
	mut changes: BoxStream<'static, Result<RawStorageChanges, RuntimeFailure>>,
) -> ReceivedRawChanges {
	let (sender, receiver) = channel();
	std::thread::spawn(move || {
		block_on(async move {
			while let Some(item) = changes.next().await {
				if sender.send(item).is_err() {
					return;
				}
			}
		})
	});
	receiver
}

/// Starts a watch of `keys` at `head`.
fn start_watch(chain: &ChainRuntime, head: WatchedHead, keys: &[&[u8]]) -> ReceivedRawChanges {
	let keys = keys.iter().map(|key| key.to_vec()).collect();
	let changes = block_on(chain.watch_raw_key_changes(GENESIS, head, keys)).unwrap();
	forward_on_thread(changes)
}

/// Starts a finalized watch of `keys` and waits for its read at the current
/// finalized head, which every watch starts with.
fn start_finalized_watch(chain: &ChainRuntime, keys: &[&[u8]]) -> ReceivedRawChanges {
	let received = start_watch(chain, WatchedHead::Finalized, keys);
	let _ = next_item_within_timeout(&received);
	received
}

fn announce_head(
	node: &Arc<Mutex<Node>>,
	provider: &ScriptedProvider,
	kind: WatchedHead,
	number: u64,
) {
	for frame in node.lock().unwrap().head_frames(kind, number) {
		notification_sender(provider).unbounded_send(frame).unwrap();
	}
}

fn store_values_at_block(node: &mut Node, number: u64, entries: &[(&[u8], &[u8])]) {
	let entries = entries.iter().map(|(key, value)| (key.to_vec(), value.to_vec())).collect();
	node.store_at_block(number, entries);
}

fn next_item_within_timeout(
	received: &ReceivedRawChanges,
) -> Result<RawStorageChanges, RuntimeFailure> {
	received.recv_timeout(TIMEOUT).expect("an item before the timeout")
}

#[test]
fn a_finalized_watch_reads_every_key_at_each_finalized_head_through_the_hub() {
	let mut node = Node::new(3, 5);
	store_values_at_block(&mut node, 3, &[(WATCHED, b"zero")]);
	store_values_at_block(&mut node, 4, &[(WATCHED, b"one")]);
	let (third, fourth) = (node.block(3), node.block(4));
	let (node, provider, chain) = serve(node);
	let received = start_watch(&chain, WatchedHead::Finalized, &[WATCHED, OTHER]);

	let first = next_item_within_timeout(&received).unwrap();
	announce_head(&node, &provider, WatchedHead::Finalized, 4);
	let later = next_item_within_timeout(&received).unwrap();

	assert_eq!((first.at, later.at), (third, fourth));
	assert_eq!(first.value, vec![(0, Some(b"zero".to_vec())), (1, None)]);
	assert_eq!(later.value, vec![(0, Some(b"one".to_vec()))]);
	assert_eq!(method_count(&provider, "Metadata_metadata_at_version"), 1);
	for legacy in LEGACY {
		assert_eq!(method_count(&provider, legacy), 0, "{legacy}");
	}
}

#[test]
fn a_finalized_watch_does_not_read_at_best_heads() {
	let mut node = Node::new(3, 5);
	store_values_at_block(&mut node, 4, &[(WATCHED, b"finalized")]);
	store_values_at_block(&mut node, 5, &[(WATCHED, b"best")]);
	let at = node.block(4);
	let (node, provider, chain) = serve(node);
	let received = start_finalized_watch(&chain, &[WATCHED]);

	announce_head(&node, &provider, WatchedHead::Best, 5);
	// Long enough for a wrongly accepted best head to be read before the
	// finalized one arrives, so the two cannot collapse into one read.
	std::thread::sleep(core::time::Duration::from_millis(200));
	announce_head(&node, &provider, WatchedHead::Finalized, 4);
	let changes = next_item_within_timeout(&received).unwrap();

	assert_eq!(changes.at, at);
	assert_eq!(changes.value, vec![(0, Some(b"finalized".to_vec()))]);
}

#[test]
fn a_best_watch_reports_every_key_first_and_then_only_what_changed() {
	let mut node = Node::new(3, 6);
	store_values_at_block(&mut node, 6, &[(WATCHED, b"one"), (OTHER, b"two")]);
	store_values_at_block(&mut node, 5, &[(WATCHED, b"one"), (OTHER, b"three")]);
	let (sixth, fifth) = (node.block(6), node.block(5));
	let (node, provider, chain) = serve(node);
	let received = start_watch(&chain, WatchedHead::Best, &[WATCHED, OTHER]);

	let first = next_item_within_timeout(&received).unwrap();
	// A reorg makes the fifth block the best one.
	announce_head(&node, &provider, WatchedHead::Best, 5);
	let later = next_item_within_timeout(&received).unwrap();

	assert_eq!((first.at, later.at), (sixth, fifth));
	assert_eq!(first.value, vec![(0, Some(b"one".to_vec())), (1, Some(b"two".to_vec()))]);
	assert_eq!(later.value, vec![(1, Some(b"three".to_vec()))]);
	for legacy in LEGACY {
		assert_eq!(method_count(&provider, legacy), 0, "{legacy}");
	}
}

#[test]
fn a_watch_reads_over_a_new_connection_after_the_old_one_closes() {
	let mut node = Node::new(3, 7);
	store_values_at_block(&mut node, 3, &[(WATCHED, b"one")]);
	store_values_at_block(&mut node, 4, &[(WATCHED, b"two")]);
	let at = node.block(4);
	let (node, provider, chain) = serve(node);
	let received = start_watch(&chain, WatchedHead::Finalized, &[WATCHED]);
	next_item_within_timeout(&received).unwrap();

	// The socket drops, and the hub follows again on a new connection.
	provider.sender.lock().unwrap().take();
	let followed_twice = |sent: &[String]| {
		sent.iter().filter(|request| request.contains("chainHead_v1_follow")).count() >= 2
	};
	assert!(followed_twice(&wait_for_sent(&provider, followed_twice)));
	let later = later_notification_sender(&provider, 0).expect("a second connection");
	for frame in node.lock().unwrap().head_frames(WatchedHead::Finalized, 4) {
		later.unbounded_send(frame).unwrap();
	}
	let changes = next_item_within_timeout(&received).unwrap();

	assert_eq!(changes.at, at);
	assert_eq!(changes.value, vec![(0, Some(b"two".to_vec()))]);
}

#[test]
fn a_read_and_the_runtime_at_a_pinned_block_go_through_the_hub() {
	let mut node = Node::new(3, 5);
	store_values_at_block(&mut node, 4, &[(WATCHED, b"at four")]);
	store_values_at_block(&mut node, 5, &[(WATCHED, b"at five")]);
	let at = node.block(4);
	let (_node, provider, chain) = serve(node);
	// The follow has reported every block once it names the best one.
	block_on(chain.heads(GENESIS)).unwrap();

	let keys = vec![WATCHED.to_vec(), OTHER.to_vec()];
	let read = block_on(chain.read_raw_keys_at(GENESIS, at.hash, keys)).unwrap();
	let runtime = block_on(chain.runtime_at(GENESIS, at)).unwrap();

	assert_eq!(read.at, at);
	assert_eq!(read.value, vec![Some(b"at four".to_vec()), None]);
	assert_eq!((runtime.at, runtime.spec_version, runtime.transaction_version), (at, 1, 1));
	assert!(Arc::ptr_eq(&runtime.metadata, &read.metadata));
	for legacy in LEGACY {
		assert_eq!(method_count(&provider, legacy), 0, "{legacy}");
	}
}

#[test]
fn a_read_and_the_runtime_at_a_block_the_hub_does_not_pin_use_the_legacy_methods() {
	let mut node = Node::new(3, 5);
	store_values_at_block(&mut node, 2, &[(WATCHED, b"at two")]);
	let at = node.block(2);
	let (_node, provider, chain) = serve(node);

	let keys = vec![WATCHED.to_vec(), OTHER.to_vec()];
	let read = block_on(chain.read_raw_keys_at(GENESIS, at.hash, keys)).unwrap();
	let runtime = block_on(chain.runtime_at(GENESIS, at)).unwrap();

	assert_eq!(read.at, at);
	assert_eq!(read.value, vec![Some(b"at two".to_vec()), None]);
	assert_eq!((runtime.at, runtime.spec_version, runtime.transaction_version), (at, 1, 1));
	assert_eq!(method_count(&provider, "state_queryStorageAt"), 1);
}

#[test]
fn a_legacy_read_fails_when_the_node_leaves_a_key_out() {
	let mut node = Node::new(3, 5);
	node.unanswered_keys.insert(OTHER.to_vec());
	let at = node.block(2).hash;
	let (_node, _provider, chain) = serve(node);

	let read = block_on(chain.read_raw_keys_at(GENESIS, at, vec![OTHER.to_vec()]));

	assert!(read.is_err());
}
