//! [`AccountNonces`] for `ChainRuntime`: the chain's nonce at the best block,
//! read on the follow hub, raised past the extrinsics this runtime submitted
//! that no block has included yet.

use parity_scale_codec::Encode;
use subxt::utils::{AccountId32, H256};

use super::{hub_failure, run_failure};
use crate::{
	chain::AccountNonces,
	chain_runtime::{At, ChainRuntime, RuntimeFailure},
};

const NEXT_NONCE: &str = "chain_next_nonce";
const ACCOUNT_NONCE: &str = "AccountNonceApi_account_nonce";

#[async_trait::async_trait]
impl AccountNonces for ChainRuntime {
	async fn next_nonce(
		&self,
		genesis: H256,
		account: &AccountId32,
	) -> Result<u64, RuntimeFailure> {
		let hub = self.follow_hub(genesis)?;
		let output = hub
			.run(
				At::Best,
				|lease| async move { lease.call(ACCOUNT_NONCE, &account.encode()).await },
			)
			.await
			.map_err(|error| run_failure(NEXT_NONCE, error))?;
		let on_chain = account_nonce(&output)?;
		let finalized =
			hub.current().await.map_err(|error| hub_failure(NEXT_NONCE, error))?.finalized;
		let mut nonces = self.nonce_tracker().lock().unwrap();
		Ok(nonces.next_nonce(genesis, account, on_chain, finalized.number))
	}

	fn note_signed(
		&self,
		genesis: H256,
		account: &AccountId32,
		nonce: u64,
		hash: H256,
		death: u64,
	) {
		self.nonce_tracker()
			.lock()
			.unwrap()
			.note_built(genesis, account, nonce, hash, death);
	}
}

/// The nonce the runtime answered, a little endian integer as wide as the
/// chain's nonce type.
fn account_nonce(output: &[u8]) -> Result<u64, RuntimeFailure> {
	if let Ok(nonce) = <[u8; 2]>::try_from(output) {
		return Ok(u16::from_le_bytes(nonce).into());
	}
	if let Ok(nonce) = <[u8; 4]>::try_from(output) {
		return Ok(u32::from_le_bytes(nonce).into());
	}
	if let Ok(nonce) = <[u8; 8]>::try_from(output) {
		return Ok(u64::from_le_bytes(nonce));
	}
	Err(RuntimeFailure::host_failure(
		NEXT_NONCE,
		format!("expected a nonce of 2, 4 or 8 bytes, got {}", output.len()),
	))
}
