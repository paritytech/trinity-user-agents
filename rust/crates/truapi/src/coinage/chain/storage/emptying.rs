//! The search for the transaction that emptied a coin's account.

use parity_scale_codec::Encode;
use subxt::utils::{AccountId32, MultiAddress};

use super::CoinageStorage;
use crate::{
	chain::{HashAndNumber, StorageWatchError},
	chain_runtime::RuntimeFailure,
	coinage::chain::{CoinageChain, Emptying},
};

impl CoinageStorage {
	/// The transaction signed by `account` in the first block after `since`
	/// that shows the account empty, given that it holds a coin at `since` and
	/// is empty at `at`.
	pub async fn find_emptying(
		&self,
		account: [u8; 32],
		since: u64,
		at: HashAndNumber,
	) -> Result<Option<Emptying>, StorageWatchError> {
		let Some(emptied) = self.find_first_empty_block(account, since, at).await? else {
			return Ok(None);
		};
		let transaction = self.find_signed_transaction(account, emptied).await?;
		Ok(transaction.map(|transaction| Emptying { transaction, block: emptied.number }))
	}

	/// The first block after `since` at which `account` holds no coin, or none
	/// when the chain has no block at a height between `since` and `at`.
	async fn find_first_empty_block(
		&self,
		account: [u8; 32],
		since: u64,
		at: HashAndNumber,
	) -> Result<Option<HashAndNumber>, StorageWatchError> {
		let (mut held, mut emptied) = (since, at);
		while emptied.number > held + 1 {
			let middle = held + (emptied.number - held) / 2;
			let Some(block) = self.block_at(middle).await? else { return Ok(None) };
			match self.coins_at(block.hash, &[account]).await?.first() {
				Some(Some(_)) => held = middle,
				_ => emptied = block,
			}
		}
		Ok(Some(emptied))
	}

	/// The hash of the first transaction in `block` that `signer` signed.
	async fn find_signed_transaction(
		&self,
		signer: [u8; 32],
		block: HashAndNumber,
	) -> Result<Option<[u8; 32]>, StorageWatchError> {
		let client = self.storage.client_at(self.genesis, block).await?;
		let extrinsics =
			client.extrinsics().fetch().await.map_err(|error| read_failure(error.into()))?;
		let address = MultiAddress::<AccountId32, ()>::Id(AccountId32(signer)).encode();
		for extrinsic in extrinsics.iter() {
			let extrinsic = extrinsic.map_err(|error| read_failure(error.into()))?;
			if extrinsic.address_bytes() == Some(address.as_slice()) {
				return Ok(Some(extrinsic.hash().0));
			}
		}
		Ok(None)
	}

	/// The block at `number`, canonical up to the finalized height.
	async fn block_at(&self, number: u64) -> Result<Option<HashAndNumber>, StorageWatchError> {
		let hash = self.blocks.block_hash(self.genesis, number).await?;
		Ok(hash.map(|hash| HashAndNumber { hash, number }))
	}
}

fn read_failure(error: subxt::Error) -> RuntimeFailure {
	RuntimeFailure::host_failure("coinage_emptied_by", error.to_string())
}
