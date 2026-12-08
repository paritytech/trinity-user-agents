//! The block readers over what the hub scanned under a hold, and over the
//! legacy path for a finalized block no follow reported.

use super::*;

/// How long the hub keeps a block pinned once it is finalized past.
const UNPIN_AFTER: Duration = Duration::from_secs(10);

/// The pause before the hub reopens a follow the node stopped.
const REOPEN_PAUSE: Duration = Duration::from_secs(1);

/// How many times the hub read a block's body and its events.
fn scan_reads(provider: &ScriptedProvider) -> (usize, usize) {
	(method_count(provider, "chainHead_v1_body"), method_count(provider, "chainHead_v1_storage"))
}

/// Finalizes block `number` and waits until the hub has scanned `scanned`
/// blocks in all.
fn finalize_and_scan(node: &Mutex<Node>, provider: &ScriptedProvider, number: u64, scanned: usize) {
	announce(node, provider, finalized_event(node, number));
	wait_until(|| scan_reads(provider) == (scanned, scanned), "the hub scans the finalized block");
}

fn unpinned(provider: &ScriptedProvider, hash: H256) -> bool {
	let named = format!("{hash:?}");
	let sent = provider.sent.lock().unwrap();
	sent.iter()
		.any(|request| request.contains("chainHead_v1_unpin") && request.contains(&named))
}

/// A transaction finalized in a block the engine holds is found there with
/// its outcome once the node has let go of the block, whether it dispatched
/// or failed, with nothing more read of the block.
#[test]
fn a_held_block_answers_with_its_outcomes_after_its_unpin_with_no_read_of_it() {
	let mut node = Node::new(3, 6);
	let at = node.block(4);
	node.fill_block(
		4,
		vec![extrinsic(1).bytes().to_vec(), extrinsic(2).bytes().to_vec()],
		system_events(&[(0, "ExtrinsicSuccess"), (1, "ExtrinsicFailed")]),
	);
	let (node, provider, chain, timer) = serve_timed(node);
	let _hold = finish(ANSWER_WAIT, chain.hold_finalized(GENESIS)).unwrap();
	wait_until(|| scan_reads(&provider) == (1, 1), "the hub scans the block it starts from");

	finalize_and_scan(&node, &provider, 4, 2);
	finalize_and_scan(&node, &provider, 5, 3);
	timer.advance(UNPIN_AFTER);
	finalize_and_scan(&node, &provider, 6, 4);
	wait_until(|| unpinned(&provider, at.hash), "the hub unpins the block");

	let hash = finish(ANSWER_WAIT, chain.block_hash(GENESIS, 4)).unwrap();
	let number = finish(ANSWER_WAIT, chain.block_number(GENESIS, at.hash)).unwrap();
	let hashes = finish(ANSWER_WAIT, chain.extrinsic_hashes(GENESIS, at.hash)).unwrap();
	let outcomes = [extrinsic(1), extrinsic(2), extrinsic(3)].map(|extrinsic| {
		finish(ANSWER_WAIT, chain.dispatch_outcome(GENESIS, at, extrinsic.hash())).unwrap()
	});

	assert_eq!((hash, number), (Some(at.hash), Some(4)));
	assert_eq!(hashes, Some(vec![extrinsic(1).hash(), extrinsic(2).hash()]));
	let failed = DispatchOutcome::Failed("Some unknown error occurred.".to_string());
	assert_eq!(outcomes, [Some(DispatchOutcome::Succeeded), Some(failed), None]);
	assert_eq!(scan_reads(&provider), (4, 4));
	assert_eq!(legacy_requests(&provider), no_requests());
	assert_eq!(timer.now(), UNPIN_AFTER);
}

/// A block finalized while no follow was open is in no record. Its height,
/// its body and its outcome are read on the legacy path at once, and the
/// blocks held around it still answer from the record.
#[test]
fn a_block_finalized_between_follows_is_read_on_the_legacy_path_at_once() {
	let mut node = Node::new(3, 8);
	let gap = node.block(5);
	node.fill_block(
		5,
		vec![extrinsic(1).bytes().to_vec()],
		system_events(&[(0, "ExtrinsicFailed")]),
	);
	let (node, provider, chain, timer) = serve_timed(node);
	let _hold = finish(ANSWER_WAIT, chain.hold_finalized(GENESIS)).unwrap();
	wait_until(|| scan_reads(&provider) == (1, 1), "the hub scans the block it starts from");
	finalize_and_scan(&node, &provider, 4, 2);

	let stop = node.lock().unwrap().stop_follows_and_finalize(6);
	for frame in stop {
		notification_sender(&provider).unbounded_send(frame).unwrap();
	}
	wait_until(|| timer.remaining().contains(&REOPEN_PAUSE), "the hub pauses before it reopens");
	timer.advance(REOPEN_PAUSE);
	wait_until(|| scan_reads(&provider) == (3, 3), "the hub scans the block it restarts from");

	let held = finish(ANSWER_WAIT, chain.block_hash(GENESIS, 4)).unwrap();
	let legacy_before = legacy_requests(&provider);
	let hash = finish(ANSWER_WAIT, chain.block_hash(GENESIS, 5)).unwrap();
	let hashes = finish(ANSWER_WAIT, chain.extrinsic_hashes(GENESIS, gap.hash)).unwrap();
	let outcome =
		finish(ANSWER_WAIT, chain.dispatch_outcome(GENESIS, gap, extrinsic(1).hash())).unwrap();

	assert_eq!(held, Some(node.lock().unwrap().block(4).hash));
	assert_eq!(legacy_before, no_requests());
	assert_eq!(hash, Some(gap.hash));
	assert_eq!(hashes, Some(vec![extrinsic(1).hash()]));
	let failed = DispatchOutcome::Failed("Some unknown error occurred.".to_string());
	assert_eq!(outcome, Some(failed));
	assert_eq!(method_count(&provider, "chain_getBlockHash"), 1);
	assert!(legacy_requests(&provider).contains(&"chain_getBlock".to_string()));
	assert_eq!(scan_reads(&provider), (3, 3));
	assert_eq!(timer.now(), REOPEN_PAUSE);
}
