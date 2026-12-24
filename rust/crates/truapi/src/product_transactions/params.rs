//! [`ProductCallParams`]: what the policy builds each attempt of a call from.

use parity_scale_codec::{Decode, Encode};
use subxt::utils::AccountId32;
use truapi::latest::{ProductAccountId, RetryRules, RetryableFailures};

use crate::durable::PolicyParams;

/// What authorizes every attempt of a call, as its ledger row keeps it.
#[derive(Encode, Decode)]
pub enum ProductCallOriginParams {
	/// Signed by a product account of the caller.
	ProductAccount {
		/// The product account the caller asked to sign with.
		requested: ProductAccountId,
		/// The account `requested` derived at registration. An attempt signed
		/// by another account, such as after a wallet switch, is never built.
		resolved_at_registration: AccountId32,
	},
}

/// A call's policy params, SCALE-encoded in its ledger row.
#[derive(Encode, Decode)]
pub struct ProductCallParams {
	/// What authorizes every attempt.
	pub origin: ProductCallOriginParams,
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
	/// The params of a call authorized by `origin`, under `rules`.
	pub fn new(origin: ProductCallOriginParams, call_data: Vec<u8>, rules: RetryRules) -> Self {
		let RetryRules { max_retries, deadline, retry_on } = rules;
		Self { origin, call_data, max_retries, deadline, retry_on }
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
