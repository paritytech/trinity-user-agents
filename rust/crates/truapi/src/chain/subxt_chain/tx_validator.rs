//! [`TxValidator`] for `ChainRuntime`.

use parity_scale_codec::Decode;
use subxt::{
	tx::{TransactionInvalid, TransactionUnknown, TransactionValid, ValidationResult},
	utils::H256,
};

use crate::{
	chain::{EncodedExtrinsic, TxValidator},
	chain_runtime::{At, ChainRuntime, Lease, RuntimeFailure},
};

const METHOD: &str = "validate";

#[async_trait::async_trait]
impl TxValidator for ChainRuntime {
	async fn validate(
		&self,
		genesis: H256,
		extrinsic: &EncodedExtrinsic,
	) -> Result<ValidationResult, RuntimeFailure> {
		let hub = self.follow_hub(genesis).await?;
		let validated = |lease: Lease| async move {
			// `TransactionSource::External`, the extrinsic, and the block it
			// is validated against.
			let mut args = vec![2u8];
			args.extend_from_slice(extrinsic.bytes());
			args.extend_from_slice(lease.block().hash.as_bytes());
			lease.call("TaggedTransactionQueue_validate_transaction", &args).await
		};
		let output = hub.run(At::Best, validated).await.map_err(|error| error.into_failure(METHOD))?;
		validation_result(&output)
	}
}

/// The verdict in the output of `TaggedTransactionQueue_validate_transaction`,
/// a `Result<ValidTransaction, TransactionValidityError>`.
fn validation_result(output: &[u8]) -> Result<ValidationResult, RuntimeFailure> {
	let verdict = match output {
		[0, valid @ ..] => TransactionValid::decode(&mut &*valid).map(ValidationResult::Valid),
		[1, 0, invalid @ ..] => {
			TransactionInvalid::decode(&mut &*invalid).map(ValidationResult::Invalid)
		},
		[1, 1, unknown @ ..] => {
			TransactionUnknown::decode(&mut &*unknown).map(ValidationResult::Unknown)
		},
		_ => Err("neither a valid nor an invalid transaction".into()),
	};
	verdict.map_err(|error| {
		RuntimeFailure::host_failure(METHOD, format!("undecodable validation result: {error}"))
	})
}
