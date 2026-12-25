//! [`CoinageWaitTag`]: what a waiting transaction waits for.

use parity_scale_codec::Encode;

use crate::{
	coinage::{Asset, operation::OpKey},
	durable::PendingSubmissionWaitTag,
};

/// Something a waiting transaction waits for. Whoever sees it happen fires the
/// tag on the durability layer, which then asks about the transaction at once.
#[derive(Clone, Debug, PartialEq, Eq, Encode)]
pub enum CoinageWaitTag {
	/// A block shows this input, and it can be spent.
	Input(Asset),
	/// The caller commits this export, so its payee has the coins.
	Commit(OpKey),
}

impl From<CoinageWaitTag> for PendingSubmissionWaitTag {
	fn from(tag: CoinageWaitTag) -> Self {
		Self(tag.encode())
	}
}
