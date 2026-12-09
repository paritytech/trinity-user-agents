//! [`ProductCallParams`]: what the policy builds each attempt of a call from.

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;
use truapi::latest::{ProductAccountId, RetryRules, RetryableFailures};

use crate::durable::PolicyParams;

/// A call's policy params, SCALE-encoded in its ledger row.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct ProductCallParams {
	/// The product account that signs every attempt.
	pub origin: ProductAccountId,
	/// The account `origin` derived at registration. An attempt signed by
	/// another account, such as after a wallet switch, is never built.
	pub account: AccountId32,
	/// The SCALE-encoded call.
	pub call_data: Vec<u8>,
	/// Attempts after the first one.
	pub max_retries: u8,
	/// Unix time in milliseconds after which no attempt is built.
	pub deadline: Option<u64>,
	/// The failures that start another attempt.
	pub retry_on: RetryableFailures,
}

impl ProductCallParams {
	/// The params of a call signed by `origin`, whose key is `account`, under
	/// `rules`.
	pub fn new(
		origin: ProductAccountId,
		account: AccountId32,
		call_data: Vec<u8>,
		rules: RetryRules,
	) -> Self {
		let RetryRules { max_retries, deadline, retry_on } = rules;
		Self { origin, account, call_data, max_retries, deadline, retry_on }
	}
}

impl From<ProductCallParams> for PolicyParams {
	fn from(params: ProductCallParams) -> Self {
		PolicyParams(params.encode())
	}
}

impl TryFrom<&PolicyParams> for ProductCallParams {
	type Error = parity_scale_codec::Error;

	fn try_from(params: &PolicyParams) -> Result<Self, Self::Error> {
		Self::decode(&mut &params.0[..])
	}
}
