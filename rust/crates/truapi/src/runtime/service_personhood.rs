//! Purpose-separated transcript for the on-device Lite enrollment operation.

use sp_crypto_hashing::blake2_256;

use crate::{
	host_logic::product_account::product_context, platform::ProductId,
	runtime::allowances::current_unix_secs,
};
use truapi::latest::{ServicePersonhoodProofError, ServicePersonhoodProofRequest};

const PURPOSE: &[u8] = b"truapi/service-personhood/enroll/v1\0";
const MAX_LIFETIME_SECS: u64 = 180;

pub(super) fn ensure_fresh(
	request: &ServicePersonhoodProofRequest,
) -> Result<(), ServicePersonhoodProofError> {
	let now = current_unix_secs().map_err(|_| ServicePersonhoodProofError::ProofFailed)?;
	if is_fresh(request.expires_at, now) {
		Ok(())
	} else {
		Err(ServicePersonhoodProofError::InvalidChallenge)
	}
}

fn is_fresh(expires_at: u64, now: u64) -> bool {
	matches!(expires_at.checked_sub(now), Some(1..=MAX_LIFETIME_SECS))
}

pub(super) fn transcript(
	product: &ProductId,
	people_genesis: [u8; 32],
	request: &ServicePersonhoodProofRequest,
) -> ([u8; 32], [u8; 32]) {
	let suffix = blake2_256(b"truapi/service-personhood/context/v1");
	let context = product_context(product, &suffix);
	let mut bytes = [0; PURPOSE.len() + 136];
	let mut rest = bytes.as_mut_slice();
	for field in [
		PURPOSE,
		&people_genesis,
		&context,
		&request.expires_at.to_be_bytes(),
		&request.nonce,
		&request.certificate_request_digest,
	] {
		let (head, tail) = rest.split_at_mut(field.len());
		head.copy_from_slice(field);
		rest = tail;
	}
	(context, blake2_256(&bytes))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn enrollment_cannot_change_service_network_challenge_or_certificate() {
		let product = ProductId::for_test("zroute.paseo");
		let request = ServicePersonhoodProofRequest {
			nonce: [1; 32],
			expires_at: 500,
			certificate_request_digest: [2; 32],
		};
		let genesis = [3; 32];
		let (ctx, message) = transcript(&product, genesis, &request);
		let (foreign_ctx, foreign_message) =
			transcript(&ProductId::for_test("other.paseo"), genesis, &request);
		assert_ne!(foreign_ctx, ctx);
		assert_ne!(foreign_message, message);
		assert_ne!(transcript(&product, [4; 32], &request).1, message);
		let renewed = ServicePersonhoodProofRequest { nonce: [5; 32], ..request.clone() };
		let new_key = ServicePersonhoodProofRequest {
			certificate_request_digest: [6; 32],
			..request.clone()
		};
		let new_expiry = ServicePersonhoodProofRequest { expires_at: 501, ..request };
		for changed in [renewed, new_key, new_expiry] {
			let (renewed_ctx, renewed_message) = transcript(&product, genesis, &changed);
			assert_eq!(renewed_ctx, ctx);
			assert_ne!(renewed_message, message);
		}
	}

	#[test]
	fn expired_and_far_future_challenges_are_invalid() {
		assert!(!is_fresh(500, 501));
		assert!(!is_fresh(500, 500));
		assert!(is_fresh(500, 499));
		assert!(is_fresh(500, 320));
		assert!(!is_fresh(500, 319));
	}
}
