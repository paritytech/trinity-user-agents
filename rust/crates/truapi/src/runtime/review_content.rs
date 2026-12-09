//! What a [`UserConfirmationReview::Content`] review shows for each kind of
//! request whose confirmation the core renders.

use subxt::Metadata;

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

/// A call a product hands over, decoded against its chain's metadata. It
/// shows as the call's pallet and function, with the whole call as JSON.
pub struct ProductCallReview<'a> {
	metadata: &'a Metadata,
	call: &'a DecodedCall,
}

impl<'a> ProductCallReview<'a> {
	/// The review of `call`, decoded against `metadata`.
	pub fn new(metadata: &'a Metadata, call: &'a DecodedCall) -> Self {
		Self { metadata, call }
	}
}

impl DescribeForReview for ProductCallReview<'_> {
	fn title(&self) -> ConfirmationTitle {
		ConfirmationTitle::Call {
			module_name: self.call.module_name().to_owned(),
			function_name: self.call.function_name().to_owned(),
		}
	}

	fn blocks(&self) -> Vec<ConfirmationBlock> {
		let call_json = self.call.to_json(self.metadata);
		let json = serde_json::to_string_pretty(&call_json).expect("a JSON value always serializes");
		vec![ConfirmationBlock::Json(json)]
	}
}

#[cfg(test)]
mod tests;
