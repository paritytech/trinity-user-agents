//! The arguments of contract calls: [`ReviveApiCallArgs`] of a simulated one and
//! [`ReviveCallArgs`] of a signed one.

use parity_scale_codec::Encode;
use subxt::ext::scale_encode::EncodeAsType;

use super::Weight;

/// Arguments of the `ReviveApi_call` runtime API.
#[derive(Encode)]
pub struct ReviveApiCallArgs<'a> {
	/// Account the call is simulated from.
	origin: [u8; 32],
	/// Contract the call is sent to.
	dest: [u8; 20],
	/// Balance sent with the call.
	value: u128,
	/// Weight limit; `None` leaves it for the node to estimate.
	gas_limit: Option<Weight>,
	/// Storage deposit limit; `None` leaves it for the node to estimate.
	storage_deposit_limit: Option<u128>,
	/// ABI-encoded call data.
	input_data: &'a [u8],
}

impl<'a> ReviveApiCallArgs<'a> {
	/// A call of `contract` with `input` from `origin`, without a value or limits.
	pub fn new(origin: &[u8; 32], contract: &[u8; 20], input: &'a [u8]) -> Self {
		Self {
			origin: *origin,
			dest: *contract,
			value: 0,
			gas_limit: None,
			storage_deposit_limit: None,
			input_data: input,
		}
	}
}

/// Arguments of the `Revive.call` extrinsic.
#[derive(Clone, EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub struct ReviveCallArgs {
	/// The contract.
	pub dest: [u8; 20],
	/// Balance sent with the call.
	pub value: u128,
	/// The most weight the call may use.
	pub weight_limit: Weight,
	/// The most balance the call may reserve for storage.
	pub storage_deposit_limit: u128,
	/// ABI-encoded call data.
	pub data: Vec<u8>,
}

impl ReviveCallArgs {
	/// The same call with its limits raised by `percent`.
	pub fn with_limit_margin(self, percent: u32) -> Self {
		let Weight { ref_time, proof_size } = self.weight_limit;
		let weight_limit = Weight {
			ref_time: raise_by_percent(ref_time.into(), percent).try_into().unwrap_or(u64::MAX),
			proof_size: raise_by_percent(proof_size.into(), percent).try_into().unwrap_or(u64::MAX),
		};
		let storage_deposit_limit = raise_by_percent(self.storage_deposit_limit, percent);
		Self { weight_limit, storage_deposit_limit, ..self }
	}
}

/// `value` raised by `percent`, rounded up.
fn raise_by_percent(value: u128, percent: u32) -> u128 {
	let margin = value.saturating_mul(percent.into()).div_ceil(100);
	value.saturating_add(margin)
}
