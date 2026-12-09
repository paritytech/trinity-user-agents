use subxt::Metadata;

use super::{ProductCallReview, content_review};
use crate::{
	chain::DecodedCall,
	platform::{
		ConfirmationBlock, ConfirmationOrigin, ConfirmationRequester, ConfirmationTitle,
		ContentReview, ProductId, UserConfirmationReview,
	},
	test_support::account_id,
};

const ASSET_HUB: &[u8] = include_bytes!(concat!(
	env!("CARGO_MANIFEST_DIR"),
	"/tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
));

/// `System::remark(b"hi")`: pallet 0, call 0, then the compact length and bytes.
const REMARK_HI: [u8; 5] = [0x00, 0x00, 0x08, 0x68, 0x69];

/// The host shows the review as given, so it has to carry the call's names for
/// the title and the whole call for the details.
#[test]
fn a_product_call_shows_its_pallet_and_function_and_the_call_as_json() {
	let metadata = Metadata::decode_from(ASSET_HUB).expect("the Asset Hub fixture decodes");
	let call = DecodedCall::decode(&metadata, &REMARK_HI).expect("the remark decodes");
	let requester = ConfirmationRequester { product_id: ProductId::for_test("myapp.dot"), brand: None };
	let origin = ConfirmationOrigin::ProductAccount(account_id("other.dot", 0));

	let review =
		content_review(requester.clone(), origin.clone(), &ProductCallReview::new(&metadata, &call));

	let details = "{\n  \"System\": {\n    \"remark\": {\n      \"remark\": \"0x6869\"\n    }\n  }\n}";
	let expected = UserConfirmationReview::Content(ContentReview {
		requester,
		origin,
		title: ConfirmationTitle::Call {
			module_name: String::from("System"),
			function_name: String::from("remark"),
		},
		blocks: vec![ConfirmationBlock::Json(details.to_owned())],
	});
	assert_eq!(review, expected);
}
