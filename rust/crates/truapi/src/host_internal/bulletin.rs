//! Bulletin store transactions, and reading stored blobs back by CID.

mod cid;
mod read;

use subxt::{ext::scale_encode::EncodeAsType, utils::H256};

use crate::{
	chain::{ExtrinsicBuildError, ExtrinsicService, MortalExtrinsic},
	host_internal::extrinsic::Sr25519Signer,
	runtime::BulletinAllowanceKey,
};

pub use cid::{BulletinCid, BulletinCidError};
pub use read::{BitswapError, bitswap_get};

/// Pallet the store transaction targets.
pub const STORE_PALLET_NAME: &str = "TransactionStorage";
/// Call name within [`STORE_PALLET_NAME`].
pub const STORE_CALL_NAME: &str = "store";
/// Pallet the renew transaction targets.
pub const RENEW_PALLET_NAME: &str = "DataRenewal";
/// Call name within [`RENEW_PALLET_NAME`]: a one-shot renewal, prepaid now,
/// that keeps the data one more retention period from its next boundary.
pub const RENEW_CALL_NAME: &str = "renew";

/// Preimage key: blake2b-256 of the raw preimage bytes.
pub fn preimage_key(value: &[u8]) -> [u8; 32] {
	sp_crypto_hashing::blake2_256(value)
}

/// Build the signed store transaction for `data` on the Bulletin chain
/// `genesis`, born at its finalized head.
pub async fn build_signed_store_transaction(
	extrinsics: &ExtrinsicService,
	genesis: H256,
	signer: &Sr25519Signer,
	data: &[u8],
) -> Result<MortalExtrinsic, ExtrinsicBuildError> {
	extrinsics
		.build_mortal_extrinsic(genesis)
		.with_call_args(STORE_PALLET_NAME, STORE_CALL_NAME, StoreCallArgs { data })
		.with_signer(signer)
		.build()
		.await
}

/// A Bulletin call an allowance account signs.
#[derive(Clone, Copy)]
pub enum BulletinCall<'data> {
	/// `TransactionStorage.store(data)`.
	Store {
		/// The bytes to store.
		data: &'data [u8],
	},
	/// `DataRenewal.renew(TransactionRef::ContentHash(content_hash))`.
	Renew {
		/// The blake2b-256 of the stored bytes.
		content_hash: [u8; 32],
	},
}

impl BulletinCall<'_> {
	/// The signed transaction of this call on the Bulletin chain `genesis`,
	/// born at its finalized head.
	pub async fn build_signed(
		self,
		extrinsics: &ExtrinsicService,
		genesis: H256,
		signer: &Sr25519Signer,
	) -> Result<MortalExtrinsic, ExtrinsicBuildError> {
		match self {
			Self::Store { data } => {
				build_signed_store_transaction(extrinsics, genesis, signer, data).await
			},
			Self::Renew { content_hash } => {
				let entry = TransactionRef::ContentHash(content_hash);
				extrinsics
					.build_mortal_extrinsic(genesis)
					.with_call_args(RENEW_PALLET_NAME, RENEW_CALL_NAME, RenewCallArgs { entry })
					.with_signer(signer)
					.build()
					.await
			},
		}
	}
}

/// The only [`BulletinAllowanceKey`] -> signer conversion in the crate. The
/// returned signer is a transient per-call value; callers must not store it.
pub fn allowance_signer(allowance: &BulletinAllowanceKey) -> Result<Sr25519Signer, String> {
	Sr25519Signer::from_secret_bytes(allowance.as_secret_bytes())
		.map_err(|reason| format!("invalid bulletin allowance key: {reason}"))
}

/// `TransactionStorage.store` arguments.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
struct StoreCallArgs<'a> {
	/// The preimage to store.
	data: &'a [u8],
}

/// `DataRenewal.renew` arguments.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
struct RenewCallArgs {
	/// The stored data to renew.
	entry: TransactionRef,
}

/// Bulletin's `TransactionRef`, by content hash only.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
enum TransactionRef {
	/// The data whose blake2b-256 is this hash.
	ContentHash([u8; 32]),
}

#[cfg(test)]
mod tests;
