use super::*;

const KEPT_FOR: Duration = Duration::from_secs(10);

fn hash(byte: u8) -> H256 {
	H256([byte; 32])
}

fn block(byte: u8, number: u64) -> HashAndNumber {
	HashAndNumber { hash: hash(byte), number }
}

fn valid(spec_version: u32) -> BlockRuntime {
	BlockRuntime::Valid { spec_version }
}

/// A record started at block 1.
fn started() -> Blocks {
	let mut blocks = Blocks::default();
	blocks.initialized(block(1, 1), hash(0), valid(7));
	blocks
}

#[test]
fn a_block_is_numbered_from_its_parent_and_keeps_its_runtime_unless_it_announces_one() {
	let mut blocks = started();

	assert_eq!(blocks.new_block(hash(2), hash(1), None), Some(block(2, 2)));
	assert_eq!(blocks.new_block(hash(3), hash(2), Some(valid(8))), Some(block(3, 3)));
	assert_eq!(blocks.new_block(hash(4), hash(3), None), Some(block(4, 4)));
	assert_eq!(blocks.new_block(hash(9), hash(8), None), None);

	assert_eq!(blocks.runtime(hash(2)), Some(&valid(7)));
	assert_eq!(blocks.runtime(hash(4)), Some(&valid(8)));
	assert_eq!(blocks.runtime(hash(9)), None);
}

#[test]
fn the_first_block_is_both_heads_until_the_follow_moves_them() {
	let mut blocks = started();
	assert_eq!(blocks.heads(), Some(Heads { finalized: block(1, 1), best: block(1, 1) }));

	blocks.new_block(hash(2), hash(1), None);
	assert_eq!(blocks.best_changed(hash(2)), Some(block(2, 2)));
	assert_eq!(blocks.best_changed(hash(9)), None);
	assert_eq!(blocks.finalized(&[hash(2)], &[], Duration::ZERO), Some(vec![block(2, 2)]));

	assert_eq!(blocks.heads(), Some(Heads { finalized: block(2, 2), best: block(2, 2) }));
}

/// A head read between follows would be one the chain has since moved past.
#[test]
fn the_heads_and_the_blocks_of_a_follow_end_with_it() {
	let mut blocks = started();
	blocks.end_generation();

	assert_eq!(blocks.heads(), None);
	assert_eq!(blocks.head(WatchedHead::Best), None);
	assert_eq!(blocks.resolve(At::Best), Resolved::Wait);
	assert_eq!(blocks.resolve(At::Block(block(1, 1))), Resolved::Wait);
}

#[test]
fn a_hash_is_pinned_unknown_or_still_to_come() {
	let mut blocks = started();
	blocks.end_generation();
	blocks.initialized(block(3, 3), hash(0), valid(7));

	assert_eq!(blocks.resolve(At::Finalized), Resolved::Pinned(block(3, 3)));
	assert_eq!(blocks.resolve(At::Block(block(3, 3))), Resolved::Pinned(block(3, 3)));
	// Finalized on the last follow, below this one's finalized block.
	assert_eq!(blocks.resolve(At::Block(block(1, 1))), Resolved::Unknown);
	// Never reported, below this follow's finalized block.
	assert_eq!(blocks.resolve(At::Block(block(0xa, 2))), Resolved::Unknown);
	assert_eq!(blocks.resolve(At::Block(block(4, 4))), Resolved::Wait);
}

#[test]
fn a_block_is_due_once_released_long_enough_with_no_lease() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), None);
	blocks.new_block(hash(0xf), hash(1), None);
	blocks.lease(hash(1));
	let finalized_at = Duration::from_secs(100);
	blocks.finalized(&[hash(2)], &[hash(0xf)], finalized_at);

	assert_eq!(blocks.take_due(finalized_at + KEPT_FOR - Duration::from_secs(1), KEPT_FOR), vec![]);
	// The leased block stays, and so does the finalized head.
	assert_eq!(blocks.take_due(finalized_at + KEPT_FOR, KEPT_FOR), vec![hash(0xf)]);

	blocks.release_lease(hash(1));
	assert_eq!(blocks.take_due(finalized_at + KEPT_FOR, KEPT_FOR), vec![hash(1)]);
	assert_eq!(blocks.resolve(At::Block(block(1, 1))), Resolved::Unknown);
	// The pruned fork block is unpinned at a height the chain has finalized.
	assert_eq!(blocks.resolve(At::Block(block(0xf, 2))), Resolved::Unknown);
	assert_eq!(blocks.resolve(At::Block(block(0xf, 3))), Resolved::Wait);
}

#[test]
fn the_finalized_list_keeps_the_newest_blocks() {
	let mut blocks = Blocks::default();
	let listed = FINALIZED_LIST_LENGTH as u64;
	let numbered = |number: u64| HashAndNumber { hash: H256::from_low_u64_be(number), number };
	blocks.initialized(numbered(0), H256::zero(), BlockRuntime::Unknown);
	for number in 1..=listed {
		blocks.new_block(numbered(number).hash, numbered(number - 1).hash, None);
		blocks.finalized(&[numbered(number).hash], &[], Duration::ZERO);
	}
	blocks.end_generation();
	blocks.initialized(numbered(listed + 5), H256::zero(), BlockRuntime::Unknown);

	assert_eq!(blocks.finalized_hash(0), None);
	assert_eq!(blocks.finalized_hash(6), Some(numbered(6).hash));
	assert_eq!(blocks.finalized_hash(listed), Some(numbered(listed).hash));
}

/// A `finalized` event that names a block the follow never reported is one
/// the record cannot follow, so it takes none of it.
#[test]
fn a_finalized_event_naming_an_unreported_block_records_nothing() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), None);

	assert_eq!(blocks.finalized(&[hash(2), hash(9)], &[], Duration::ZERO), None);

	assert_eq!(blocks.head(WatchedHead::Finalized), Some(block(1, 1)));
	assert_eq!(blocks.finalized_hash(2), None);
}

/// A height read outside the follow that lies below a full list is not
/// listed, and every block the list holds stays in it.
#[test]
fn a_height_below_a_full_finalized_list_is_left_out() {
	let mut blocks = Blocks::default();
	let listed = FINALIZED_LIST_LENGTH as u64;
	let numbered = |number: u64| HashAndNumber { hash: H256::from_low_u64_be(number), number };
	for number in 10..10 + listed {
		blocks.note_finalized(numbered(number));
	}

	blocks.note_finalized(numbered(3));

	assert_eq!(blocks.finalized_hash(3), None);
	assert_eq!(blocks.finalized_hash(10), Some(numbered(10).hash));
	assert_eq!(blocks.finalized_hash(9 + listed), Some(numbered(9 + listed).hash));
}

#[test]
fn a_height_is_answered_from_the_finalized_list_then_the_best_chain() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), None);
	blocks.new_block(hash(3), hash(2), None);
	blocks.new_block(hash(4), hash(3), None);
	// A fork of block 3 that is not on the best chain.
	blocks.new_block(hash(0xf), hash(2), None);
	blocks.best_changed(hash(4));
	blocks.finalized(&[hash(2)], &[], Duration::ZERO);

	assert_eq!(blocks.finalized_hash(1), Some(hash(1)));
	assert_eq!(blocks.finalized_hash(3), None);
	assert_eq!(blocks.at_height(1), AtHeight::Block(hash(1)));
	assert_eq!(blocks.at_height(2), AtHeight::Block(hash(2)));
	assert_eq!(blocks.at_height(3), AtHeight::Block(hash(3)));
	assert_eq!(blocks.at_height(4), AtHeight::Block(hash(4)));
	assert_eq!(blocks.at_height(5), AtHeight::AboveBest);
	// Below the finalized block and never listed.
	assert_eq!(blocks.at_height(0), AtHeight::Unread);
}

/// The blocks above the finalized one end with their follow, so only the
/// finalized list answers while there is no follow.
#[test]
fn only_the_finalized_list_answers_a_height_between_follows() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), None);
	blocks.best_changed(hash(2));
	blocks.end_generation();

	assert_eq!(blocks.at_height(1), AtHeight::Block(hash(1)));
	assert_eq!(blocks.at_height(2), AtHeight::Unread);
	assert_eq!(blocks.at_height(3), AtHeight::Unread);
}

#[test]
fn a_block_is_numbered_while_pinned_or_listed() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), None);
	blocks.note_finalized(block(0xa, 0));

	assert_eq!(blocks.parent(hash(2)), Some(hash(1)));
	assert_eq!(blocks.number_of(hash(2)), Some(2));
	assert_eq!(blocks.number_of(hash(0xa)), Some(0));
	assert_eq!(blocks.at_height(0), AtHeight::Block(hash(0xa)));
	assert_eq!(blocks.number_of(hash(9)), None);

	blocks.end_generation();
	assert_eq!(blocks.number_of(hash(2)), None);
	assert_eq!(blocks.number_of(hash(1)), Some(1));
}

/// What a scan of `block` records, with no extrinsics and no events.
fn scan(block: HashAndNumber) -> ScannedBlock {
	ScannedBlock { block, extrinsics: Vec::new(), events: Vec::new(), spec_version: Some(7) }
}

/// Reports and finalizes block `n` as `hash(n)` for every `n` in `from..=to`.
fn finalize(blocks: &mut Blocks, from: u8, to: u8) {
	for number in from..=to {
		blocks.new_block(hash(number), hash(number - 1), None);
		blocks.finalized(&[hash(number)], &[], Duration::ZERO);
	}
}

#[test]
fn a_new_hold_wants_blocks_from_the_finalized_block_it_was_registered_at() {
	let mut blocks = started();
	finalize(&mut blocks, 2, 3);

	blocks.hold(1);

	assert!(!blocks.holds_want(2));
	assert!(blocks.holds_want(3));
	assert!(blocks.holds_want(3 + OPEN_HOLD_LENGTH));
	assert!(!blocks.holds_want(4 + OPEN_HOLD_LENGTH));
}

#[test]
fn a_hold_registered_before_any_follow_wants_blocks_from_the_first_one_reported() {
	let mut blocks = Blocks::default();
	blocks.hold(1);
	assert!(!blocks.holds_want(1));

	blocks.initialized(block(5, 5), hash(4), valid(7));

	assert!(!blocks.holds_want(4));
	assert!(blocks.holds_want(5));
}

/// A hold registered or opened again between follows has no finalized block
/// to open at: the last follow's is stale, and the chain may be far past it
/// by the time the next follow reports.
#[test]
fn a_hold_opened_between_follows_opens_at_the_next_follows_first_block() {
	let register: fn(&mut Blocks) = |blocks| blocks.hold(2);
	let open_again: fn(&mut Blocks) = |blocks| blocks.update_hold(1, None, None);
	for open in [register, open_again] {
		let mut blocks = started();
		blocks.hold(1);
		blocks.update_hold(1, Some(1), Some(1));
		blocks.end_generation();

		open(&mut blocks);
		let far = 1 + OPEN_HOLD_LENGTH + 100;
		blocks.initialized(block(5, far), hash(4), valid(7));

		assert!(blocks.holds_want(far) && !blocks.holds_want(far - 1));
	}
}

/// A node that is behind restarts the follow below the block an open hold
/// opened at. A hold with a last block keeps the floor its holder set.
#[test]
fn a_lower_first_block_lowers_an_open_hold_only() {
	let mut blocks = started();
	finalize(&mut blocks, 2, 5);
	blocks.hold(1);
	blocks.hold(2);
	blocks.update_hold(2, Some(5), Some(9));
	blocks.end_generation();

	blocks.initialized(block(3, 3), hash(2), valid(7));
	assert!(blocks.holds_want(3));
	blocks.release_hold(1);

	assert!(!blocks.holds_want(3));
	assert!(blocks.holds_want(5));
}

#[test]
fn a_hold_with_a_last_block_wants_its_range_alone() {
	let mut blocks = started();
	blocks.hold(1);

	blocks.update_hold(1, Some(4), Some(6));

	assert_eq!([3, 4, 6, 7].map(|number| blocks.holds_want(number)), [false, true, true, false]);
}

/// A hold that opens again keeps from the finalized block of that moment,
/// below the floor its rows left it with, and never rises while it stays
/// open.
#[test]
fn a_hold_that_opens_again_keeps_from_the_finalized_block_then() {
	let mut blocks = started();
	finalize(&mut blocks, 2, 4);
	blocks.hold(1);
	blocks.update_hold(1, Some(5), Some(9));
	assert!(!blocks.holds_want(4));

	blocks.update_hold(1, Some(5), None);
	finalize(&mut blocks, 5, 6);
	blocks.update_hold(1, Some(6), None);

	assert!(blocks.holds_want(4));
	assert!(!blocks.holds_want(3));
}

#[test]
fn a_scanned_block_is_kept_while_a_hold_keeps_it() {
	let mut blocks = started();
	blocks.hold(1);
	blocks.hold(2);
	finalize(&mut blocks, 2, 4);
	for number in 1..=4 {
		blocks.record_scanned(scan(block(number, u64::from(number))));
	}
	let kept = |blocks: &Blocks| [1, 2, 3, 4].map(|number| blocks.scanned(hash(number)).is_some());
	assert_eq!(kept(&blocks), [true; 4]);

	blocks.update_hold(1, Some(3), Some(8));
	assert_eq!(kept(&blocks), [true; 4]);
	blocks.update_hold(2, Some(2), Some(8));
	assert_eq!(kept(&blocks), [false, true, true, true]);
	blocks.release_hold(2);
	assert_eq!(kept(&blocks), [false, false, true, true]);
	blocks.release_hold(1);
	assert_eq!(kept(&blocks), [false; 4]);
}

#[test]
fn a_block_no_hold_wants_is_not_recorded() {
	let mut blocks = started();
	blocks.record_scanned(scan(block(1, 1)));
	assert_eq!(blocks.scanned(hash(1)), None);

	blocks.hold(1);
	blocks.update_hold(1, Some(1), Some(1));
	blocks.record_scanned(scan(block(2, 2)));

	assert_eq!(blocks.scanned(hash(2)), None);
}

/// The scan record answers a height and a hash after the follow that
/// reported them is gone and the finalized list has moved past them.
#[test]
fn the_scan_record_answers_a_height_and_a_hash_between_follows() {
	let mut blocks = started();
	blocks.hold(1);
	blocks.record_scanned(scan(block(1, 1)));
	blocks.end_generation();
	for number in 2..=u64::try_from(FINALIZED_LIST_LENGTH).unwrap() + 1 {
		blocks.note_finalized(HashAndNumber { hash: H256::from_low_u64_be(number), number });
	}
	assert_eq!(blocks.finalized_hash(1), None);

	assert_eq!(blocks.at_height(1), AtHeight::Block(hash(1)));
	assert_eq!(blocks.number_of(hash(1)), Some(1));
}

#[test]
fn the_metadata_of_a_runtime_is_read_at_a_pinned_block_that_runs_it() {
	let mut blocks = started();
	blocks.new_block(hash(2), hash(1), Some(valid(8)));

	assert_eq!(blocks.pinned_with_spec_version(7), Some(hash(1)));
	assert_eq!(blocks.pinned_with_spec_version(8), Some(hash(2)));
	assert_eq!(blocks.pinned_with_spec_version(9), None);
}
