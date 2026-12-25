//! The fee estimate of the transaction payment pallet.

use parity_scale_codec::{Decode, Encode};

use super::{EvmContractError, Weight};
use crate::chain::{EncodedExtrinsic, RuntimeApiCaller};

/// The fee that including `extrinsic` costs its signer now.
pub async fn estimate_fee(
	runtime: &mut impl RuntimeApiCaller,
	extrinsic: &EncodedExtrinsic,
) -> Result<u128, EvmContractError> {
	let bytes = extrinsic.bytes();
	let length = u32::try_from(bytes.len()).expect("an extrinsic is far below 4 GiB");
	let input = [bytes, &length.encode()].concat();
	let output = runtime
		.call("TransactionPaymentApi_query_info", &input)
		.await
		.map_err(|error| EvmContractError::FeeEstimate(error.into()))?;
	let info = RuntimeDispatchInfo::decode(&mut &output[..]);
	Ok(info.map_err(EvmContractError::MalformedFee)?.partial_fee)
}

/// `pallet_transaction_payment::RuntimeDispatchInfo` over a `u128` balance.
#[derive(Decode)]
struct RuntimeDispatchInfo {
	/// Weight of the extrinsic.
	_weight: Weight,
	/// Index of its dispatch class.
	_class: u8,
	/// Its fee without a tip.
	partial_fee: u128,
}
