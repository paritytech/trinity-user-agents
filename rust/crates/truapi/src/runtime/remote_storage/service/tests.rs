use std::sync::Arc;

use futures::executor::block_on;

use super::*;
use crate::runtime::remote_storage::{plan::PlanTarget, provider::SignedTerms};
use truapi::latest::RemoteStorageStoreChunkError;

fn photos() -> ProductId {
	ProductId::for_test("photos.dot")
}

#[test]
fn a_requested_chunk_reaches_the_upload() {
	let service = Arc::new(RemoteStorageService::default());
	let upload_id = service.new_upload_id();
	let mut request = service.request_chunk(&photos(), upload_id, 0, 3);
	assert_eq!(service.deliver_chunk(&photos(), upload_id, 0, b"abc".to_vec()), Ok(()));
	assert_eq!(block_on(request.chunk()), Some(b"abc".to_vec()));
}

#[test]
fn a_chunk_from_another_product_or_of_another_range_is_refused() {
	let service = Arc::new(RemoteStorageService::default());
	let upload_id = service.new_upload_id();
	let _request = service.request_chunk(&photos(), upload_id, 0, 3);
	assert_eq!(
		service.deliver_chunk(&ProductId::for_test("drive.dot"), upload_id, 0, b"abc".to_vec()),
		Err(RemoteStorageStoreChunkError::UnknownUpload),
		"a product must not inject bytes into another product's upload"
	);
	assert_eq!(
		service.deliver_chunk(&photos(), upload_id, 1, b"abc".to_vec()),
		Err(RemoteStorageStoreChunkError::UnexpectedChunk)
	);
	assert_eq!(
		service.deliver_chunk(&photos(), upload_id, 0, b"ab".to_vec()),
		Err(RemoteStorageStoreChunkError::UnexpectedChunk)
	);
}

#[test]
fn a_cancelled_upload_takes_no_more_chunks() {
	let service = Arc::new(RemoteStorageService::default());
	let upload_id = service.new_upload_id();
	drop(service.request_chunk(&photos(), upload_id, 0, 3));
	assert_eq!(
		service.deliver_chunk(&photos(), upload_id, 0, b"abc".to_vec()),
		Err(RemoteStorageStoreChunkError::UnknownUpload)
	);
}

#[test]
fn a_bucket_checkpoints_after_enough_writes_or_time() {
	let service = RemoteStorageService::default();
	let due: Vec<bool> = (0..CHECKPOINT_EVERY_WRITES).map(|_| service.record_write(1, 0)).collect();
	assert_eq!(due.iter().filter(|due| **due).count(), 1, "one checkpoint per batch of writes");
	assert!(due[CHECKPOINT_EVERY_WRITES as usize - 1], "the batch's last write checkpoints");
	assert!(!service.record_write(1, 1), "counting starts again after a checkpoint");
	assert!(service.record_write(1, CHECKPOINT_EVERY_MILLIS), "an old commitment is checkpointed");
	assert!(!service.record_write(2, CHECKPOINT_EVERY_MILLIS), "buckets count apart");
}

fn terms(nonce: u64) -> SignedTerms {
	SignedTerms {
		max_bytes: 1_000,
		duration: 50,
		price_per_byte: 2,
		valid_until: 200,
		nonce,
		signature: subxt::utils::MultiSignature::Sr25519([0; 64]),
	}
}

#[test]
fn quoted_terms_serve_only_their_owner_and_target() {
	let service = RemoteStorageService::default();
	let target = PlanTarget { bytes: 1_000, funded_until: 5_000 };
	service.keep_terms([1; 32], target, terms(3));
	assert_eq!(service.quoted_terms([1; 32], &target), Some(terms(3)));
	let larger = PlanTarget { bytes: 2_000, ..target };
	assert_eq!(
		service.quoted_terms([1; 32], &larger),
		None,
		"a plan for another target must not reuse a price quoted for this one"
	);
	service.keep_terms([1; 32], larger, terms(4));
	assert_eq!(
		service.quoted_terms([1; 32], &target),
		Some(terms(3)),
		"a product compares several targets, and quoting one keeps the others"
	);
	assert_eq!(service.quoted_terms([2; 32], &target), None, "terms are signed for one owner");
	service.forget_terms([1; 32]);
	assert_eq!(service.quoted_terms([1; 32], &target), None, "redeemed terms cannot be used again");
}

#[test]
fn only_the_latest_quotes_are_kept() {
	let service = RemoteStorageService::default();
	let target = |bytes| PlanTarget { bytes, funded_until: 5_000 };
	for bytes in 0..=QUOTES_KEPT_PER_OWNER as u64 {
		service.keep_terms([1; 32], target(bytes), terms(bytes));
	}
	assert_eq!(service.quoted_terms([1; 32], &target(0)), None, "the oldest quote makes room");
	assert_eq!(service.quoted_terms([1; 32], &target(1)), Some(terms(1)));
}
