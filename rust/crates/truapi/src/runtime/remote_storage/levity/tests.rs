use subxt::utils::H256;

use super::{
	FreeTerms, FreeTermsError, LevityRecord,
	record::KeptBlob,
};

const RETENTION: u32 = 100;

fn blob(byte: u8, size: u64, expires_at: u32) -> KeptBlob {
	KeptBlob { id: H256::repeat_byte(byte), size, expires_at }
}

#[test]
fn used_bytes_count_only_what_bulletin_still_keeps() {
	let mut record = LevityRecord::new_empty();
	record.keep(vec![blob(1, 10, 50), blob(2, 20, 150)], 0);
	assert_eq!(record.used_bytes(40), 30);
	assert_eq!(record.used_bytes(50), 20, "a blob past its expiry no longer counts");
	record.keep(vec![blob(3, 5, 200)], 60);
	assert_eq!(
		record.blobs,
		[blob(2, 20, 150), blob(3, 5, 200)],
		"expired blobs are dropped on the next write"
	);
}

#[test]
fn a_blob_stored_again_keeps_its_later_expiry() {
	let mut record = LevityRecord::new_empty();
	record.keep(vec![blob(1, 10, 150)], 0);
	record.keep(vec![blob(1, 10, 120)], 0);
	assert_eq!(record.blobs, [blob(1, 10, 150)]);
	assert_eq!(record.used_bytes(0), 10, "one blob counts once");
}

#[test]
fn only_reachable_blobs_that_expire_too_early_are_renewed() {
	let mut record = LevityRecord::new_empty();
	record.keep(vec![blob(1, 10, 50), blob(2, 10, 50), blob(3, 10, 500)], 0);
	let reachable = [H256::repeat_byte(1), H256::repeat_byte(3), H256::repeat_byte(9)];
	assert_eq!(
		record.due_for_renewal(&reachable, 200),
		[H256::repeat_byte(1)],
		"blob 2 is no longer in the tree, blob 3 lasts long enough, blob 9 was never stored here"
	);
	record.renewed(H256::repeat_byte(1), RETENTION);
	assert_eq!(record.blobs[0], blob(1, 10, 150));
}

const TERMS: FreeTerms = FreeTerms { now: 1_000, now_block: 10, retention: RETENTION };

#[test]
fn a_free_plan_ends_within_one_retention_period() {
	let latest = 1_000 + 6 * u64::from(RETENTION);
	assert_eq!(TERMS.latest_funded_until(), latest);
	assert_eq!(TERMS.check(0, 1_024, latest), Ok(10 + RETENTION));
	assert_eq!(TERMS.check(0, 1_024, 1_007), Ok(12), "an end between blocks rounds up");
	assert_eq!(
		TERMS.check(0, 1_024, latest + 1),
		Err(FreeTermsError::NotAvailable { latest_funded_until: latest }),
		"a longer target is refused, not shortened"
	);
	assert_eq!(
		TERMS.check(0, 1_024, 1_000),
		Err(FreeTermsError::NotAvailable { latest_funded_until: latest })
	);
}

#[test]
fn a_free_plan_cannot_hold_less_than_the_product_stores() {
	assert_eq!(TERMS.check(2_048, 1_024, 1_600), Err(FreeTermsError::BelowUsage));
	assert_eq!(TERMS.check(1_024, 1_024, 1_600), Ok(110));
}
