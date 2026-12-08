//! [`TxValidator`] for `ChainRuntime`, as a runtime call on the chain's
//! follow hub.

use parity_scale_codec::{Decode, Encode};
use subxt::{
	tx::{TransactionInvalid, TransactionUnknown, TransactionValid, ValidationResult},
	utils::H256,
};

use super::run_failure;
use crate::{
	chain::{EncodedExtrinsic, TxValidator},
	chain_runtime::{At, ChainRuntime, RuntimeFailure, encode_hex},
};

const METHOD: &str = "validate";
const VALIDATE_TRANSACTION: &str = "TaggedTransactionQueue_validate_transaction";

/// `TransactionSource::External`, the source of a transaction a client
/// submits.
const EXTERNAL_SOURCE: u8 = 2;

#[async_trait::async_trait]
impl TxValidator for ChainRuntime {
	async fn validate(
		&self,
		genesis: H256,
		extrinsic: &EncodedExtrinsic,
	) -> Result<ValidationResult, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		let output = hub
			.run(At::Best, |lease| async move {
				let mut arguments = vec![EXTERNAL_SOURCE];
				arguments.extend_from_slice(extrinsic.bytes());
				lease.block().hash.encode_to(&mut arguments);
				lease.call(VALIDATE_TRANSACTION, &arguments).await
			})
			.await
			.map_err(|error| run_failure(METHOD, error))?;
		validation_result(&output)
	}
}

/// The verdict in the `TransactionValidity` the runtime answered: valid,
/// invalid or unknown, told apart by the leading `Result` and error bytes as
/// Subxt tells them apart.
fn validation_result(output: &[u8]) -> Result<ValidationResult, RuntimeFailure> {
	let undecodable = |error: parity_scale_codec::Error| {
		RuntimeFailure::host_failure(METHOD, format!("undecodable validation result: {error}"))
	};
	match output {
		[0, valid @ ..] => TransactionValid::decode(&mut &*valid)
			.map(ValidationResult::Valid)
			.map_err(undecodable),
		[1, 0, invalid @ ..] => TransactionInvalid::decode(&mut &*invalid)
			.map(ValidationResult::Invalid)
			.map_err(undecodable),
		[1, 1, unknown @ ..] => TransactionUnknown::decode(&mut &*unknown)
			.map(ValidationResult::Unknown)
			.map_err(undecodable),
		_ => Err(RuntimeFailure::host_failure(
			METHOD,
			format!("unexpected validation result {}", encode_hex(output)),
		)),
	}
}
