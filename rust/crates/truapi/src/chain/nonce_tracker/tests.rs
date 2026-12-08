use super::*;

const GENESIS: H256 = H256([0xab; 32]);
const OTHER_CHAIN: H256 = H256([0xcd; 32]);
const DEATH: u64 = 64;

fn account() -> AccountId32 {
	AccountId32([1; 32])
}

fn hash(byte: u8) -> H256 {
	H256([byte; 32])
}

/// A tracker in which `account` built and submitted an extrinsic for each of
/// `nonces`, hashed by its nonce.
fn submitted(nonces: &[u8]) -> NonceTracker {
	let mut tracker = NonceTracker::default();
	for nonce in nonces {
		tracker.note_built(GENESIS, &account(), u64::from(*nonce), hash(*nonce), DEATH);
		tracker.note_submitted(GENESIS, hash(*nonce));
	}
	tracker
}

fn next(tracker: &mut NonceTracker, on_chain: u64) -> u64 {
	tracker.next_nonce(GENESIS, &account(), on_chain, 0)
}

/// Once the chain has included them, its own nonce is the answer again.
#[test]
fn the_chain_nonce_wins_once_it_passes_the_live_extrinsics() {
	let mut tracker = submitted(&[5, 6]);

	assert_eq!(next(&mut tracker, 7), 7);
}

#[test]
fn submitting_a_hash_that_was_never_built_records_nothing() {
	let mut tracker = NonceTracker::default();

	tracker.note_submitted(GENESIS, hash(5));

	assert_eq!(next(&mut tracker, 5), 5);
}

#[test]
fn a_built_extrinsic_is_forgotten_at_its_death_too() {
	let mut tracker = NonceTracker::default();
	tracker.note_built(GENESIS, &account(), 5, hash(5), DEATH);

	tracker.next_nonce(GENESIS, &account(), 5, DEATH);
	tracker.note_submitted(GENESIS, hash(5));

	assert_eq!(next(&mut tracker, 5), 5);
}

/// The nonce a dropped extrinsic held is taken again, so the later ones do
/// not wait behind a gap.
#[test]
fn the_nonce_of_a_dropped_extrinsic_is_reused_before_a_higher_one() {
	let mut tracker = submitted(&[5, 6, 7]);

	tracker.forget(GENESIS, hash(6));

	assert_eq!(next(&mut tracker, 5), 6);
	tracker.note_built(GENESIS, &account(), 6, hash(9), DEATH);
	tracker.note_submitted(GENESIS, hash(9));
	assert_eq!(next(&mut tracker, 5), 8);
}

#[test]
fn accounts_and_chains_are_tracked_apart() {
	let mut tracker = submitted(&[5]);
	let other = AccountId32([2; 32]);

	assert_eq!(tracker.next_nonce(GENESIS, &other, 5, 0), 5);
	assert_eq!(tracker.next_nonce(OTHER_CHAIN, &account(), 5, 0), 5);
	tracker.forget(OTHER_CHAIN, hash(5));
	assert_eq!(next(&mut tracker, 5), 6);
}

/// A submission the node gave no verdict on stays tracked but holds no
/// nonce, so the next build is not pushed past a nonce the chain may never
/// see used. Submitted again, it holds its nonce again.
#[test]
fn an_uncertain_extrinsic_holds_its_nonce_only_once_submitted_again() {
	let mut tracker = submitted(&[5, 6]);

	tracker.note_uncertain(GENESIS, hash(5));
	let uncertain = next(&mut tracker, 5);
	tracker.note_submitted(GENESIS, hash(5));
	let submitted_again = next(&mut tracker, 5);
	tracker.note_uncertain(GENESIS, hash(5));
	tracker.forget(GENESIS, hash(5));
	tracker.note_submitted(GENESIS, hash(5));

	assert_eq!([uncertain, submitted_again, next(&mut tracker, 5)], [5, 7, 5]);
}

#[test]
fn an_uncertain_extrinsic_is_forgotten_at_its_death_too() {
	let mut tracker = submitted(&[5]);
	tracker.note_uncertain(GENESIS, hash(5));

	tracker.next_nonce(GENESIS, &account(), 5, DEATH);
	tracker.note_submitted(GENESIS, hash(5));

	assert_eq!(next(&mut tracker, 5), 5);
}
