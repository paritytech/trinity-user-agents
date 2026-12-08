use super::*;
use truapi::latest::{HostSignPayloadRequest, HostSignRawRequest, ProductAccountTxPayload};

use crate::{
	platform::{ProductContext, ResourceAllocationReview},
	test_support::{
		StubPlatform, account_id, dot_test_stack, paseo_test_stack, raw_payload, sign_payload_data,
	},
};
use PermissionAuthorizationStatus::{Authorized, Denied};

fn consent_answering(
	decisions: impl IntoIterator<Item = PermissionDecision>,
) -> (Arc<StubPlatform>, ProductConsent) {
	let platform = Arc::new(StubPlatform {
		permission_confirmation_decisions: Mutex::new(decisions.into_iter().collect()),
		..StubPlatform::default()
	});
	(platform.clone(), ProductConsent::new(platform, dot_test_stack()))
}

fn access(consent: &ProductConsent, requester: &str) -> PermissionAuthorizationStatus {
	futures::executor::block_on(consent.account_access(
		&ProductId::for_test(requester),
		&ProductId::for_test("peopl.dot"),
		consent.platform.as_ref(),
	))
	.expect("the stub answers every prompt")
}

fn prompts(platform: &StubPlatform) -> usize {
	platform.account_access_reviews.lock().unwrap().len()
}

/// Resetting a product drops what it was allowed once, not what others were.
#[test]
fn a_product_reset_forgets_only_that_products_allow_once() {
	let (platform, consent) = consent_answering([
		PermissionDecision::AllowOnce,
		PermissionDecision::AllowOnce,
		PermissionDecision::Deny,
	]);
	access(&consent, "myapp.dot");
	access(&consent, "other.dot");
	consent.forget_allowed_once_for(&ProductId::for_test("myapp.dot"));
	assert_eq!(
		(access(&consent, "other.dot"), access(&consent, "myapp.dot"), prompts(&platform)),
		(Authorized, Denied, 3)
	);
}

/// A decision changed in settings applies at once, even over Allow once.
#[test]
fn a_stored_decision_overrides_allow_once() {
	let (platform, consent) = consent_answering([PermissionDecision::AllowOnce]);
	access(&consent, "myapp.dot");
	futures::executor::block_on(set_authorization_status(
		platform.as_ref(),
		CoreStorageKey::product_account_access_authorization(
			&ProductId::for_test("myapp.dot"),
			&ProductId::for_test("peopl.dot"),
		),
		Denied,
	))
	.unwrap();
	assert_eq!((access(&consent, "myapp.dot"), prompts(&platform)), (Denied, 1));
}

/// Answering the prompt clears a refusal stored for the executable alone, so
/// the manifest grant override no longer contradicts the answer.
#[test]
fn a_prompt_answer_clears_the_executable_refusal() {
	let (platform, consent) = consent_answering([PermissionDecision::AllowAlways]);
	let (requester, target) = (ProductId::for_test("myapp.dot"), ProductId::for_test("peopl.dot"));
	futures::executor::block_on(set_authorization_status(
		platform.as_ref(),
		CoreStorageKey::account_access_authorization(&requester, &target),
		Denied,
	))
	.unwrap();

	access(&consent, "myapp.dot");

	assert_eq!(
		futures::executor::block_on(
			crate::host_internal::permissions::account_access_status(
				platform.as_ref(),
				&requester,
				&target,
			)
		)
		.unwrap(),
		Authorized
	);
}

/// Two calls racing for the same decision raise one prompt, and the
/// second reuses its answer instead of asking again.
#[test]
fn a_request_waiting_for_the_prompt_reuses_its_answer() {
	let (release, gate) = futures::channel::oneshot::channel();
	let platform = Arc::new(StubPlatform {
		permission_confirmation_decisions: Mutex::new(
			[PermissionDecision::AllowOnce, PermissionDecision::Deny].into(),
		),
		account_access_confirmation_gate: Mutex::new(Some(gate)),
		..StubPlatform::default()
	});
	let consent = ProductConsent::new(platform.clone(), dot_test_stack());
	let (requester, target) = (ProductId::for_test("myapp.dot"), ProductId::for_test("peopl.dot"));
	let (first, second, ()) = futures::executor::block_on(async {
		futures::join!(
			consent.account_access(&requester, &target, platform.as_ref()),
			consent.account_access(&requester, &target, platform.as_ref()),
			async { release.send(()).unwrap() },
		)
	});
	assert_eq!((first.unwrap(), second.unwrap(), prompts(&platform)), (Authorized, Authorized, 1));
}

/// A trusted label is trusted only under an id the stack serves, so
/// `dim2.testnet` on a paseo stack is asked like any other product.
#[test]
fn a_trusted_label_off_the_stack_is_asked_for_account_access() {
	let platform = Arc::new(StubPlatform {
		permission_confirmation_decisions: Mutex::new([PermissionDecision::Deny].into()),
		..StubPlatform::default()
	});
	let consent = ProductConsent::new(platform.clone(), paseo_test_stack());
	assert_eq!(
		(access(&consent, "dim2.paseo"), access(&consent, "dim2.testnet"), prompts(&platform)),
		(Authorized, Denied, 1)
	);
}

/// A trusted product skips the review of its own operations, but only under
/// an id the stack serves.
#[test]
fn a_trusted_label_off_the_stack_does_not_skip_a_review() {
	let stack = paseo_test_stack();
	let skips = |product_id: &str| {
		let product = ProductContext::new(ProductId::for_test(product_id));
		let review = UserConfirmationReview::ResourceAllocation(ResourceAllocationReview {
			calling_product_id: product.product_id.clone(),
			resources: vec![],
		});
		skips_review(&stack, AccountCaller::Local { product: &product }, &review)
	};
	assert_eq!([skips("dim2.paseo"), skips("dim2.testnet")], [true, false]);
}

fn transaction_signed_by(owner: &str) -> ProductAccountTxPayload {
	ProductAccountTxPayload {
		signer: account_id(owner, 0),
		genesis_hash: [1; 32],
		call_data: vec![0],
		extensions: vec![],
		tx_ext_version: 0,
	}
}

/// A product uses its own account without any grant, so a transaction or its
/// payload signed with it leaves the user nothing to approve. Another
/// product's account still asks.
#[test]
fn a_product_signs_a_transaction_with_its_own_account_without_a_review() {
	let stack = dot_test_stack();
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let skips = |owner: &str| {
		let calling_product_id = Some(product.product_id.clone());
		let transaction =
			UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
				calling_product_id: calling_product_id.clone(),
				payload: transaction_signed_by(owner),
			});
		let payload = UserConfirmationReview::SignPayload(SignPayloadReview::Product {
			calling_product_id,
			request: Box::new(HostSignPayloadRequest {
				account: account_id(owner, 0),
				payload: sign_payload_data(),
			}),
		});
		[transaction, payload]
			.map(|review| skips_review(&stack, AccountCaller::Local { product: &product }, &review))
	};
	assert_eq!([skips("myapp.dot"), skips("other.dot")], [[true, true], [false, false]]);
}

/// Only a transaction and its signing payload skip the review for the
/// product's own account; raw signing still asks.
#[test]
fn a_product_signing_raw_bytes_with_its_own_account_is_reviewed() {
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let review = UserConfirmationReview::SignRaw(SignRawReview::Product {
		calling_product_id: Some(product.product_id.clone()),
		request: HostSignRawRequest { account: account_id("myapp.dot", 0), payload: raw_payload() },
		watermarked: false,
	});
	let skips =
		skips_review(&dot_test_stack(), AccountCaller::Local { product: &product }, &review);
	assert!(!skips, "unwatermarked raw bytes may be a transaction's signing payload");
}

/// The phone reviews every request a paired host relays, its product's own
/// account included, since the paired host cannot show what it signs.
#[test]
fn a_relayed_own_account_transaction_is_reviewed() {
	let product_id = ProductId::for_test("myapp.dot");
	let review = UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
		calling_product_id: Some(product_id.clone()),
		payload: transaction_signed_by("myapp.dot"),
	});
	let caller = AccountCaller::Remote { product_id: Some(&product_id) };
	assert!(
		!skips_review(&dot_test_stack(), caller, &review),
		"the paired host cannot show what it relays, so the phone reviews it",
	);
}
