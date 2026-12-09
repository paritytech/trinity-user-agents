//! A call a product hands over through `create_and_submit_transaction`.

use super::*;
use crate::{
	chain::DecodedCall,
	platform::{
		ConfirmationBlock, ConfirmationOrigin, ConfirmationRequester, ConfirmationTitle,
		ContentReview, ProductBrand,
	},
	runtime::review_content::ProductCallReview,
};
use subxt::Metadata;
use truapi::versioned::signing::{
	HostCreateAndSubmitTransactionError, HostCreateAndSubmitTransactionRequest,
};

const ASSET_HUB: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
));

/// `System::remark(b"hi")`.
const REMARK_HI: [u8; 5] = [0x00, 0x00, 0x08, 0x68, 0x69];

fn hand_over(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	origin_owner: &str,
	genesis_hash: [u8; 32],
) -> Result<(), CallError<v01::HostCreateAndSubmitTransactionError>> {
	let request = HostCreateAndSubmitTransactionRequest::V1(v01::HostCreateAndSubmitTransactionRequest {
		name: v01::DurableTransactionName { group: "group".into(), key: "key".into() },
		origin: v01::TransactionOrigin::ProductAccount(account_id(origin_owner, 0)),
		genesis_hash,
		call_data: REMARK_HI.to_vec(),
		retry_rules: v01::RetryRules {
			max_retries: 1,
			deadline: None,
			retry_on: v01::RetryableFailures { expired: true, rejected: true },
		},
	});
	let cx = CallContext::default();
	futures::executor::block_on(host.create_and_submit_transaction(&cx, request))
		.map(|_| ())
		.map_err(|error| error.map_domain(|HostCreateAndSubmitTransactionError::V1(error)| error))
}

fn signed_in_host(platform: Arc<StubPlatform>) -> ProductRuntimeHost<RemoteAccountHolder> {
	let host = ProductRuntimeHost::new(platform, runtime_config("myapp.dot"), Spawner::for_test());
	install_pairing_session(&host, sso_session_info());
	host
}

/// Confirms the remark through the product's accounts, as the handler does
/// once the call decodes.
fn confirm_remark(
	host: &ProductRuntimeHost<RemoteAccountHolder>,
	origin_owner: &str,
) -> Result<(), AuthorityError> {
	let metadata = Metadata::decode_from(ASSET_HUB).expect("the Asset Hub fixture decodes");
	let call = DecodedCall::decode(&metadata, &REMARK_HI).expect("the remark decodes");
	let session = host.accounts.current_session().expect("a user is signed in");
	let origin = account_id(origin_owner, 0);
	let review = ProductCallReview::new(&metadata, &call);
	futures::executor::block_on(host.accounts.confirm_product_call(
		&session,
		&CallContext::default(),
		&origin,
		&review,
	))
}

#[test]
fn a_call_on_a_chain_outside_the_stack_is_unsupported() {
	let host = signed_in_host(Arc::new(StubPlatform::default()));

	let error = hand_over(&host, "myapp.dot", [0x99; 32]).expect_err("the chain is not the stack's");

	std::assert_matches!(
		error,
		CallError::Domain(v01::HostCreateAndSubmitTransactionError::UnsupportedChain)
	);
}

#[test]
fn a_call_without_a_signed_in_user_is_denied() {
	let host =
		ProductRuntimeHost::new(stub_platform(), runtime_config("myapp.dot"), Spawner::for_test());
	let asset_hub = host.connection.services.stack().chains().asset_hub;

	let error = hand_over(&host, "myapp.dot", asset_hub).expect_err("nobody is signed in");

	std::assert_matches!(
		error,
		CallError::Domain(v01::HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}

/// Another product's account needs that product's grant, as signing with it
/// does.
#[test]
fn a_call_for_an_account_the_product_was_not_granted_is_denied() {
	let host = signed_in_host(Arc::new(StubPlatform::default()));
	let asset_hub = host.connection.services.stack().chains().asset_hub;

	let error = hand_over(&host, "other-product.dot", asset_hub).expect_err("no grant covers it");

	std::assert_matches!(
		error,
		CallError::Domain(v01::HostCreateAndSubmitTransactionError::PermissionDenied)
	);
}

/// The product's own account needs no grant, so its call leaves the user
/// nothing to approve.
#[test]
fn a_products_own_call_opens_no_prompt() {
	let platform = Arc::new(StubPlatform::default());
	let host = signed_in_host(platform.clone());

	confirm_remark(&host, "myapp.dot").expect("the own account needs no approval");

	assert_eq!(*platform.content_reviews.lock().unwrap(), vec![]);
}

/// The host shows the review as given, so it carries the asking product's
/// brand, the account that signs and the rendered call.
#[test]
fn a_call_for_another_products_account_asks_with_the_rendered_review() {
	let platform = Arc::new(StubPlatform { content_confirmed: true, ..Default::default() });
	let manifest = r#"{"$v":1,"displayName":"My App","description":"d","icon":{"cid":"c","format":"png"}}"#;
	cache_manifest_entry(&platform, "myapp.dot", Some(manifest.to_owned()), 0);
	let host = signed_in_host(platform.clone());

	confirm_remark(&host, "other-product.dot").expect("the user approves");

	let details = "{\n  \"System\": {\n    \"remark\": {\n      \"remark\": \"0x6869\"\n    }\n  }\n}";
	let expected = ContentReview {
		requester: ConfirmationRequester {
			product_id: ProductId::for_test("myapp.dot"),
			brand: Some(ProductBrand { display_name: "My App".into(), icon: None }),
		},
		origin: ConfirmationOrigin::ProductAccount(account_id("other-product.dot", 0)),
		title: ConfirmationTitle::Call {
			module_name: "System".into(),
			function_name: "remark".into(),
		},
		blocks: vec![ConfirmationBlock::Json(details.into())],
	};
	assert_eq!(*platform.content_reviews.lock().unwrap(), vec![expected]);
}

#[test]
fn a_declined_call_is_rejected() {
	let host = signed_in_host(Arc::new(StubPlatform::default()));

	let error = confirm_remark(&host, "other-product.dot").expect_err("the user declines");

	std::assert_matches!(error, AuthorityError::Rejected);
}
