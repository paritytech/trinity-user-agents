//! [`AccountNonces`]: the nonce an account's next transaction takes.

use subxt::utils::{AccountId32, H256};

use crate::chain_runtime::RuntimeFailure;

/// The nonce an account's next transaction takes on a chain.
#[async_trait::async_trait]
pub trait AccountNonces: Send + Sync {
	/// The account's next nonce, counting the transactions it has submitted
	/// that no block includes yet, so two transactions built in a row do not
	/// share one.
	async fn next_nonce(&self, genesis: H256, account: &AccountId32)
	-> Result<u64, RuntimeFailure>;

	/// Records that the extrinsic `hash` was signed for `account` with a
	/// `nonce` read from [`Self::next_nonce`], and dies at block `death`.
	fn note_signed(
		&self,
		_genesis: H256,
		_account: &AccountId32,
		_nonce: u64,
		_hash: H256,
		_death: u64,
	) {
	}
}
