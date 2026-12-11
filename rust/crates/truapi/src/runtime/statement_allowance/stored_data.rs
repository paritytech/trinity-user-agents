//! [`StoredData`]: what Bulletin stores under a content hash.

use std::collections::HashMap;

use parity_scale_codec::{Decode, Encode};
use sp_crypto_hashing::twox_128;

use super::{ChainStateError, StatementAllowanceError, key_hash, rpc::RpcClient};

/// Data Bulletin stores under a content hash, as of one block.
#[derive(Debug, PartialEq)]
pub struct StoredData {
	/// Size of the data in bytes.
	pub size: u64,
	/// Bulletin block at which the data expires: the block of its last store
	/// or renewal plus the retention period.
	pub stored_until: u32,
	/// Whether a prepaid renewal extends the data at `stored_until`.
	pub prepaid_renewal: bool,
}

impl StoredData {
	/// What Bulletin stores under `content_hash` at its best block.
	///
	/// `None` when Bulletin stores nothing under the hash, which is also how
	/// data whose retention period ended reads.
	pub async fn fetch(
		rpc: &RpcClient,
		content_hash: &[u8; 32],
	) -> Result<Option<Self>, StatementAllowanceError> {
		let at = rpc.best_head().await?;
		let location_key =
			storage_map_key("TransactionStorage", "TransactionByContentHash", content_hash);
		let Some(location) = rpc.get_storage_at(&location_key, &at).await? else {
			return Ok(None);
		};
		let (block, index) =
			<(u32, u32)>::decode(&mut &location[..]).map_err(ChainStateError::StoredDataDecode)?;

		let transactions_key =
			storage_map_key("TransactionStorage", "Transactions", &block.encode());
		let transactions = rpc
			.get_storage_at(&transactions_key, &at)
			.await?
			.ok_or(ChainStateError::StoredTransactionMissing { block, index })?;
		let transactions = Vec::<TransactionInfo>::decode(&mut &transactions[..])
			.map_err(ChainStateError::StoredDataDecode)?;
		let transaction = usize::try_from(index)
			.ok()
			.and_then(|index| transactions.get(index))
			.ok_or(ChainStateError::StoredTransactionMissing { block, index })?;

		let retention_key =
			[twox_128(b"TransactionStorage"), twox_128(b"RetentionPeriod")].concat();
		let retention = rpc
			.get_storage_at(&retention_key, &at)
			.await?
			.ok_or(ChainStateError::RetentionPeriodMissing)?;
		let retention =
			u32::decode(&mut &retention[..]).map_err(ChainStateError::StoredDataDecode)?;

		let renewal_key = storage_map_key("DataRenewal", "Renewals", content_hash);
		let renewal = match rpc.get_storage_at(&renewal_key, &at).await? {
			Some(renewal) => Some(
				Renewal::decode(&mut &renewal[..]).map_err(ChainStateError::StoredDataDecode)?,
			),
			None => None,
		};

		Ok(Some(Self {
			size: u64::from(transaction.size),
			stored_until: block.saturating_add(retention),
			prepaid_renewal: renewal.is_some_and(|renewal| renewal.paid),
		}))
	}

	/// The sizes of the data Bulletin stores under `content_hashes` at its
	/// best block, in the order given, `None` where it stores nothing.
	///
	/// Two storage round trips for the whole set: the locations, then the
	/// blocks they name.
	pub async fn fetch_sizes(
		rpc: &RpcClient,
		content_hashes: &[[u8; 32]],
	) -> Result<Vec<Option<u64>>, StatementAllowanceError> {
		let at = rpc.best_head().await?;
		let location_keys: Vec<Vec<u8>> = content_hashes
			.iter()
			.map(|hash| storage_map_key("TransactionStorage", "TransactionByContentHash", hash))
			.collect();
		let mut locations = Vec::with_capacity(content_hashes.len());
		for location in rpc.get_storage_many_at(&location_keys, &at).await? {
			locations.push(match location {
				Some(location) => Some(
					<(u32, u32)>::decode(&mut &location[..])
						.map_err(ChainStateError::StoredDataDecode)?,
				),
				None => None,
			});
		}

		let mut blocks: Vec<u32> = locations.iter().flatten().map(|(block, _)| *block).collect();
		blocks.sort_unstable();
		blocks.dedup();
		let block_keys: Vec<Vec<u8>> = blocks
			.iter()
			.map(|block| storage_map_key("TransactionStorage", "Transactions", &block.encode()))
			.collect();
		let mut transactions = HashMap::new();
		for (block, stored) in blocks.iter().zip(rpc.get_storage_many_at(&block_keys, &at).await?) {
			if let Some(stored) = stored {
				let stored = Vec::<TransactionInfo>::decode(&mut &stored[..])
					.map_err(ChainStateError::StoredDataDecode)?;
				transactions.insert(*block, stored);
			}
		}

		locations
			.into_iter()
			.map(|location| {
				let Some((block, index)) = location else {
					return Ok(None);
				};
				let transaction = transactions
					.get(&block)
					.and_then(|stored| stored.get(usize::try_from(index).ok()?))
					.ok_or(ChainStateError::StoredTransactionMissing { block, index })?;
				Ok(Some(u64::from(transaction.size)))
			})
			.collect()
	}
}

/// The key of a storage map entry hashed with `Blake2_128Concat`.
fn storage_map_key(pallet: &str, item: &str, encoded_key: &[u8]) -> Vec<u8> {
	[
		twox_128(pallet.as_bytes()).as_slice(),
		twox_128(item.as_bytes()).as_slice(),
		&key_hash::blake2_128_concat(encoded_key),
	]
	.concat()
}

/// One entry of `TransactionStorage.Transactions`.
#[derive(Decode)]
#[cfg_attr(test, derive(Encode))]
struct TransactionInfo {
	_chunk_root: [u8; 32],
	_content_hash: [u8; 32],
	_hashing: u8,
	_cid_codec: u64,
	size: u32,
	_extrinsic_index: u32,
	_block_chunks: u32,
	_meta: u8,
}

/// A `DataRenewal.Renewals` value.
#[derive(Decode)]
#[cfg_attr(test, derive(Encode))]
struct Renewal {
	_account: [u8; 32],
	_recurring: bool,
	paid: bool,
}

#[cfg(test)]
mod tests;
