//! [`AccountNonces`] for `ChainRuntime`: the chain's nonce at the best block,
//! read on the follow hub, raised past the nonces it submitted.

use parity_scale_codec::{Decode, Encode};
use subxt::utils::{AccountId32, H256};

use crate::{
	chain::{AccountNonces, MortalExtrinsic},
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
		let hub = self.follow_hub(genesis).await?;
		// Read ahead of the call, so a transaction a block includes while the
		// call runs is not forgotten as dead under the call's older nonce.
		let heads = hub.current().await.map_err(|error| error.into_failure(NEXT_NONCE))?;
		let output = hub
			.run(
				At::Best,
				|lease| async move { lease.call(ACCOUNT_NONCE, &account.encode()).await },
			)
			.await
			.map_err(|error| error.into_failure(NEXT_NONCE))?;
		let on_chain = u32::decode(&mut &*output)
			.map_err(|error| RuntimeFailure::host_failure(NEXT_NONCE, error.to_string()))?;
		let mut nonces = self.nonces.lock().unwrap();
		Ok(nonces.next_nonce(genesis, account, on_chain.into(), heads.finalized.number))
	}

	fn note_signed(
		&self,
		genesis: H256,
		account: &AccountId32,
		nonce: u64,
		extrinsic: &MortalExtrinsic,
	) {
		let (hash, death) = (extrinsic.extrinsic.hash(), extrinsic.mortality.death());
		self.nonces.lock().unwrap().note_signed(hash, genesis, account, nonce, death);
	}
}
