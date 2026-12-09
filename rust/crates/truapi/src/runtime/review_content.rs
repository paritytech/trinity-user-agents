//! What a [`UserConfirmationReview::Content`] review shows for each kind of
//! request whose confirmation the core renders.

use crate::{
	chain::DecodedCall,
	platform::{
		ConfirmationBlock, ConfirmationOrigin, ConfirmationRequester, ConfirmationTitle,
		ContentReview, UserConfirmationReview,
	},
};

/// Renders a request for a [`UserConfirmationReview::Content`] review. Each
/// kind of request whose confirmation the core renders implements it, so a new
/// kind needs no change in the hosts.
pub trait DescribeForReview {
	/// What the request is about.
	fn title(&self) -> ConfirmationTitle;

	/// The request's details, in the order the host shows them.
	fn blocks(&self) -> Vec<ConfirmationBlock>;
}

/// The review asking `requester` to confirm `request` for `origin`.
pub fn content_review(
	requester: ConfirmationRequester,
	origin: ConfirmationOrigin,
	request: &dyn DescribeForReview,
) -> UserConfirmationReview {
	UserConfirmationReview::Content(ContentReview {
		requester,
		origin,
		title: request.title(),
		blocks: request.blocks(),
	})
}

/// A call a product hands over through `create_and_submit_transaction`. It
/// shows as the call's pallet and function, with the whole call as JSON.
pub struct ProductCallDescription<'a> {
	call: &'a DecodedCall,
}

impl<'a> ProductCallDescription<'a> {
	/// The description of `call`.
	pub fn new(call: &'a DecodedCall) -> Self {
		Self { call }
	}
}

impl DescribeForReview for ProductCallDescription<'_> {
	fn title(&self) -> ConfirmationTitle {
		ConfirmationTitle::Call {
			module_name: self.call.module_name().to_owned(),
			function_name: self.call.function_name().to_owned(),
		}
	}

	fn blocks(&self) -> Vec<ConfirmationBlock> {
		let call_json = self.call.to_json();
		let json =
			serde_json::to_string_pretty(&call_json).expect("a JSON value always serializes");
		vec![ConfirmationBlock::Json(json)]
	}
}
