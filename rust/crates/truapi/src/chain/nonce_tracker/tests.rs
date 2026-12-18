use subxt::utils::{AccountId32, H256};

use super::NonceTracker;

#[test]
fn the_next_nonce_is_past_every_submitted_one_until_it_is_dropped_or_dies() {
	let (genesis, account, death) = (H256([1; 32]), AccountId32([2; 32]), 70);
	let mut tracker = NonceTracker::default();
	for nonce in 5..8u8 {
		tracker.note_signed(H256([nonce; 32]), genesis, &account, nonce.into(), death);
	}
	tracker.set_submitted(H256([5; 32]), true);
	tracker.set_submitted(H256([6; 32]), true);

	assert_eq!(tracker.next_nonce(genesis, &account, 5, 10), 7);
	assert_eq!(tracker.next_nonce(genesis, &account, 9, 10), 9);
	assert_eq!(tracker.next_nonce(H256([3; 32]), &account, 5, death), 5);
	assert_eq!(tracker.next_nonce(genesis, &AccountId32([4; 32]), 5, 10), 5);

	tracker.set_submitted(H256([6; 32]), false);
	assert_eq!(tracker.next_nonce(genesis, &account, 5, death - 1), 6);
	assert_eq!(tracker.next_nonce(genesis, &account, 5, death), 5);
}
