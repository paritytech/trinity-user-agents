//! A call a product hands over through `create_and_submit_transaction`, on a
//! pairing host.

use super::*;
use crate::{
	chain::DecodedCall,
	platform::{
		ConfirmationBlock, ConfirmationOrigin, ConfirmationRequester, ConfirmationTitle,
		ContentReview, ProductBrand,
	},
	runtime::review_content::ProductCallDescription,
};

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
	let metadata = asset_hub_fixture_metadata();
	let call = DecodedCall::decode(&metadata, &REMARK_HI_CALL).expect("the remark decodes");
	let session = host.accounts.current_session().expect("a user is signed in");
	let origin = account_id(origin_owner, 0);
	let description = ProductCallDescription::new(&call);
	futures::executor::block_on(host.accounts.confirm_product_call(
		&session,
		&CallContext::default(),
		&origin,
		&description,
	))
}

fn remark_review(brand: Option<ProductBrand>) -> ContentReview {
	let details =
		"{\n  \"System\": {\n    \"remark\": {\n      \"remark\": \"0x6869\"\n    }\n  }\n}";
	ContentReview {
		requester: ConfirmationRequester { product_id: ProductId::for_test("myapp.dot"), brand },
		origin: ConfirmationOrigin::ProductAccount(account_id("other-product.dot", 0)),
		title: ConfirmationTitle::Call {
			module_name: "System".into(),
			function_name: "remark".into(),
		},
		blocks: vec![ConfirmationBlock::Json(details.into())],
	}
}

/// A pairing host runs no durable engine, so it serves no product calls.
#[test]
fn a_pairing_host_does_not_serve_product_calls() {
	let host = signed_in_host(Arc::new(StubPlatform::default()));
	let asset_hub = host.connection.services.stack().chains().asset_hub;
	let request = remark_hand_over_request("myapp.dot", asset_hub);

	let result = futures::executor::block_on(
		host.create_and_submit_transaction(&CallContext::default(), request),
	);

	std::assert_matches!(result, Err(CallError::Unsupported));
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
	let manifest =
		r#"{"$v":1,"displayName":"My App","description":"d","icon":{"cid":"c","format":"png"}}"#;
	cache_manifest_entry(&platform, "myapp.dot", Some(manifest.to_owned()), 0);
	let host = signed_in_host(platform.clone());

	confirm_remark(&host, "other-product.dot").expect("the user approves");

	let brand = ProductBrand { display_name: "My App".into(), icon: None };
	assert_eq!(*platform.content_reviews.lock().unwrap(), vec![remark_review(Some(brand))]);
}

/// A product whose manifest gives no brand is still asked about, and the host
/// shows its id.
#[test]
fn a_product_without_a_brand_is_asked_about_by_its_id() {
	let platform = Arc::new(StubPlatform { content_confirmed: true, ..Default::default() });
	cache_manifest(&platform, "myapp.dot", "{}", 0);
	let host = signed_in_host(platform.clone());

	confirm_remark(&host, "other-product.dot").expect("the user approves");

	assert_eq!(*platform.content_reviews.lock().unwrap(), vec![remark_review(None)]);
}

/// Declining the prompt keeps the call from going further.
#[test]
fn a_declined_call_is_rejected() {
	let host = signed_in_host(Arc::new(StubPlatform::default()));

	let error = confirm_remark(&host, "other-product.dot").expect_err("the user declines");

	std::assert_matches!(error, AuthorityError::Rejected);
}
