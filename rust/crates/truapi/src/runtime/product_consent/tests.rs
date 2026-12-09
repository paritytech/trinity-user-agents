use super::*;
use truapi::latest::{
	HostAccountSignVrfRequest, HostSignPayloadRequest, HostSignPayloadWithLegacyAccountRequest,
	HostSignRawRequest, HostSignRawWithLegacyAccountRequest, LegacyAccountTxPayload,
	ProductAccountTxPayload,
};

use crate::{
	platform::{
		ConfirmationRequester, ConfirmationTitle, ContentReview, ProductContext,
		ResourceAllocationReview, SignVrfReview,
	},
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

/// Every review that asks `caller` for a signature by `owner`'s first account,
/// through the product calls and the legacy-account calls.
fn signing_reviews(caller: &ProductId, owner: &str) -> [UserConfirmationReview; 8] {
	let calling_product_id = Some(caller.clone());
	let account = account_id(owner, 0);
	let legacy = LegacySigningAccount::Product(account.clone());
	[
		UserConfirmationReview::CreateTransaction(CreateTransactionReview::Product {
			calling_product_id: calling_product_id.clone(),
			payload: transaction_signed_by(owner),
		}),
		UserConfirmationReview::SignPayload(SignPayloadReview::Product {
			calling_product_id: calling_product_id.clone(),
			request: Box::new(HostSignPayloadRequest {
				account: account.clone(),
				payload: sign_payload_data(),
			}),
		}),
		UserConfirmationReview::SignRaw(SignRawReview::Product {
			calling_product_id,
			request: HostSignRawRequest { account: account.clone(), payload: raw_payload() },
			watermarked: false,
		}),
		UserConfirmationReview::SignVrf(SignVrfReview {
			calling_product_id: caller.clone(),
			request: HostAccountSignVrfRequest {
				account: account.clone(),
				transcript_label: b"ctx".to_vec(),
				items: vec![],
			},
		}),
		UserConfirmationReview::CreateTransaction(CreateTransactionReview::LegacyAccount {
			account: legacy.clone(),
			payload: LegacyAccountTxPayload {
				signer: [1; 32],
				genesis_hash: [1; 32],
				call_data: vec![0],
				extensions: vec![],
				tx_ext_version: 0,
			},
		}),
		UserConfirmationReview::SignPayload(SignPayloadReview::LegacyAccount {
			account,
			request: Box::new(HostSignPayloadWithLegacyAccountRequest {
				signer: String::from("legacy"),
				payload: sign_payload_data(),
			}),
		}),
		UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
			account: legacy,
			request: legacy_raw_request(),
			watermarked: false,
		}),
		product_call_review(caller, owner),
	]
}

/// The review of a call `caller` hands over for `owner`'s first account.
fn product_call_review(caller: &ProductId, owner: &str) -> UserConfirmationReview {
	UserConfirmationReview::Content(ContentReview {
		requester: ConfirmationRequester { product_id: caller.clone(), brand: None },
		origin: ConfirmationOrigin::ProductAccount(account_id(owner, 0)),
		title: ConfirmationTitle::Call {
			module_name: String::from("System"),
			function_name: String::from("remark"),
		},
		blocks: vec![],
	})
}

fn legacy_raw_request() -> HostSignRawWithLegacyAccountRequest {
	HostSignRawWithLegacyAccountRequest { signer: String::from("legacy"), payload: raw_payload() }
}

/// A product uses its own account without any grant, so whatever it signs with
/// it, by whichever call, leaves the user nothing to approve.
#[test]
fn a_product_signs_with_its_own_account_without_a_review() {
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let skips = signing_reviews(&product.product_id, "myapp.dot").map(|review| {
		skips_review(&dot_test_stack(), AccountCaller::Local { product: &product }, &review)
	});
	assert_eq!(skips, [true; 8]);
}

/// Signing with another product's account needs that product's grant, which
/// the user confirms.
#[test]
fn a_product_signing_with_another_products_account_is_reviewed() {
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let skips = signing_reviews(&product.product_id, "other.dot").map(|review| {
		skips_review(&dot_test_stack(), AccountCaller::Local { product: &product }, &review)
	});
	assert_eq!(skips, [false; 8]);
}

/// A product the stack trusts hands over calls for other products' accounts
/// as it signs transactions with them.
#[test]
fn a_trusted_product_hands_over_a_call_for_another_products_account_without_a_review() {
	let product = ProductContext::new(ProductId::for_test("dim2.dot"));
	let review = product_call_review(&product.product_id, "other.dot");
	let caller = AccountCaller::Local { product: &product };
	assert!(
		skips_review(&dot_test_stack(), caller, &review),
		"a product the stack trusts approves transactions for any account without a prompt"
	);
}

/// The wallet's identity account belongs to no product, so a product signing
/// with it is asked.
#[test]
fn a_product_signing_with_the_identity_account_is_reviewed() {
	let product = ProductContext::new(ProductId::for_test("myapp.dot"));
	let review = UserConfirmationReview::SignRaw(SignRawReview::LegacyAccount {
		account: LegacySigningAccount::Identity,
		request: legacy_raw_request(),
		watermarked: false,
	});
	let caller = AccountCaller::Local { product: &product };
	assert!(!skips_review(&dot_test_stack(), caller, &review), "the identity is the user's");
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
