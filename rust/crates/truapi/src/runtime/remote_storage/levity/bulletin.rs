//! [`Bulletin`]: the Bulletin chain as a product's Levity storage reaches it.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::sync::Arc;

use parity_scale_codec::Decode;
use sp_crypto_hashing::twox_128;
use subxt::utils::H256;
use truapi::CallContext;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use crate::{
	host_internal::bulletin::{BulletinCall, BulletinCid, bitswap_get},
	runtime::{
		BulletinAllowanceKey, PREIMAGE_SUBMIT_TIMEOUT,
		bulletin_rpc::BulletinSubmitError,
		remote_storage::backend::BackendError,
		services::RuntimeServices,
		statement_allowance::{fetch_block_number, rpc::RpcClient},
	},
};

/// The Bulletin chain, for one call of a product.
pub struct Bulletin {
	services: Arc<RuntimeServices>,
	cx: CallContext,
	client: subxt_rpcs::RpcClient,
	rpc: RpcClient,
}

impl Bulletin {
	/// Connect to the stack's Bulletin chain for the call `cx`.
	pub async fn connect(
		services: Arc<RuntimeServices>,
		cx: CallContext,
	) -> Result<Self, BackendError> {
		let client = services.bulletin.client("remote storage").await.map_err(failed)?;
		let rpc = RpcClient::new(client.clone());
		Ok(Self { services, cx, client, rpc })
	}

	/// The number of the chain head.
	pub async fn head(&self) -> Result<u32, BackendError> {
		fetch_block_number(&self.rpc).await.map_err(failed)
	}

	/// How many blocks Bulletin keeps stored data for,
	/// `TransactionStorage.RetentionPeriod`.
	pub async fn retention_period(&self) -> Result<u32, BackendError> {
		let key = [twox_128(b"TransactionStorage"), twox_128(b"RetentionPeriod")].concat();
		let bytes = self
			.rpc
			.get_storage(&key)
			.await
			.map_err(failed)?
			.ok_or_else(|| failed("Bulletin has no retention period"))?;
		u32::decode(&mut &bytes[..]).map_err(failed)
	}

	/// The stored bytes whose blake2b-256 is `id`, checked against it.
	pub async fn get(&self, id: H256) -> Result<Vec<u8>, BackendError> {
		let cid = BulletinCid::from(id.0);
		match bitswap_get(&self.client, &cid).await {
			Ok(Some(bytes)) if cid.matches(&bytes) => Ok(bytes),
			Ok(Some(_)) => Err(BackendError::VerificationFailed),
			Ok(None) => Err(BackendError::Lost),
			Err(error) => Err(failed(error)),
		}
	}

	/// Submit `call` signed by `allowance`, and return the block it was built
	/// on, which is at most the block that included it.
	pub async fn submit(
		&self,
		allowance: &BulletinAllowanceKey,
		call: BulletinCall<'_>,
	) -> Result<u32, BackendError> {
		let deadline = Instant::now() + PREIMAGE_SUBMIT_TIMEOUT;
		match self.services.bulletin.submit(&self.cx, deadline, allowance, call).await {
			Ok(block) => u32::try_from(block).map_err(failed),
			Err(BulletinSubmitError::AllowanceRejected { .. }) => Err(BackendError::QuotaExhausted),
			Err(error) => Err(failed(error)),
		}
	}
}

fn failed(error: impl core::fmt::Display) -> BackendError {
	BackendError::Failed { reason: error.to_string() }
}
