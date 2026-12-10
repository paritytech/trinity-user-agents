//! The attestations an account holds on People, which the stack refresh's
//! check of the DUB reads.

use truapi::latest::GenericError;

use super::{statement_allowance, statement_store_rpc::StatementStoreRpc};
use crate::stack::AttestationAllowances;

/// Reads `PeopleLite.AttestationAllowance` over a runtime's People client,
/// whose connections pass the stack's genesis check.
pub struct PeopleAttestationAllowances {
	people: StatementStoreRpc,
}

impl PeopleAttestationAllowances {
	/// Reads over the People client of `people`, the runtime's statement
	/// store.
	pub fn new(people: StatementStoreRpc) -> Self {
		Self { people }
	}
}

#[async_trait::async_trait]
impl AttestationAllowances for PeopleAttestationAllowances {
	async fn attestations_left(&self, verifier: [u8; 32]) -> Result<u32, GenericError> {
		use parity_scale_codec::DecodeAll;

		let people = self
			.people
			.chain_client("DUB attester check")
			.await
			.map_err(|error| GenericError::from(error.to_string()))?;
		let stored = people
			.rpc()
			.get_storage(&attestation_allowance_key(&verifier))
			.await
			.map_err(|error| GenericError::from(error.to_string()))?;
		let Some(bytes) = stored else { return Ok(0) };
		u32::decode_all(&mut bytes.as_slice()).map_err(|error| {
			GenericError::from(format!("PeopleLite.AttestationAllowance is not a u32: {error}"))
		})
	}
}

/// The key of `verifier`'s entry in `PeopleLite.AttestationAllowance`, a map
/// hashed with `Blake2_128Concat`.
fn attestation_allowance_key(verifier: &[u8; 32]) -> Vec<u8> {
	[
		sp_crypto_hashing::twox_128(b"PeopleLite").as_slice(),
		&sp_crypto_hashing::twox_128(b"AttestationAllowance"),
		&statement_allowance::blake2_128_concat(verifier),
	]
	.concat()
}

#[cfg(test)]
mod tests;
