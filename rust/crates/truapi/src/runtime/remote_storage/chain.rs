//! [`CapacityChain`]: the storage provider pallet on the Capacity chain, read
//! and written as a bucket owner.

use std::sync::Arc;

use futures::StreamExt;
use parity_scale_codec::Decode;
use scale_decode::DecodeAsType;
use subxt::{
	dynamic::Value,
	utils::{AccountId32, H256, MultiSignature},
};

use super::{key::RemoteStorageKey, proofs::Commitment, provider::SignedTerms};
use crate::{
	chain::{
		BlockBackend, DispatchOutcome, ExtrinsicService, TxSubmitter, WatchEvent, WatchedStorage,
	},
	chain_runtime::ChainRuntime,
};

const PALLET: &str = "StorageProvider";
const RUNTIME_API: &str = "StorageProviderApi";

/// A storage agreement between a bucket and its provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Agreement {
	/// The provider's account.
	pub provider: [u8; 32],
	/// Most bytes the bucket may hold.
	pub max_bytes: u64,
	/// Anchor block at which the provider stops being bound to the data.
	pub expires_at: u32,
}

/// What a provider charges and accepts, from its on-chain settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProviderSettings {
	/// Price per byte per anchor block, for new terms, extensions and top-ups.
	pub price_per_byte: u128,
	/// Shortest agreement duration, in anchor blocks.
	pub min_duration: u32,
	/// Longest agreement duration, in anchor blocks.
	pub max_duration: u32,
}

impl ProviderSettings {
	/// What `bytes` cost over `blocks` anchor blocks.
	pub fn price_of(&self, bytes: u64, blocks: u32) -> u128 {
		self.price_per_byte.saturating_mul(u128::from(bytes)).saturating_mul(u128::from(blocks))
	}
}

/// The chain's clock: agreements are measured in anchor blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorClock {
	/// The current anchor block.
	pub block: u32,
	/// Milliseconds per anchor block.
	pub block_time_millis: u64,
}

/// An agreement change the bucket owner submits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgreementChange {
	/// Move the end of the agreement to `duration` anchor blocks from now.
	Extend {
		/// New remaining duration, in anchor blocks.
		duration: u32,
	},
	/// Raise the agreement's bytes by `bytes`.
	TopUp {
		/// Bytes to add.
		bytes: u64,
	},
}

/// Why a chain read or submission failed.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum ChainError {
	/// The chain could not be read or reached.
	#[display("Capacity chain unavailable: {reason}")]
	Unavailable {
		/// Why.
		reason: String,
	},
	/// The chain's state is not what the pallet stores.
	#[display("unexpected Capacity chain state: {reason}")]
	Unexpected {
		/// What is wrong.
		reason: String,
	},
	/// The signer could not pay the fees or what the call charges.
	#[display("the bucket account cannot pay: {_0}")]
	Unpayable(#[error(not(source))] String),
	/// The node refused the extrinsic as invalid, for the reason it gave.
	#[display("the extrinsic is invalid: {_0}")]
	Invalid(#[error(not(source))] String),
	/// The extrinsic dispatched and failed, with the error the runtime named.
	#[display("the extrinsic failed: {_0}")]
	Failed(#[error(not(source))] String),
}

/// The storage provider pallet of the chain `genesis`.
#[derive(Clone)]
pub struct CapacityChain {
	chain: ChainRuntime,
	extrinsics: Arc<ExtrinsicService>,
	genesis: H256,
}

impl CapacityChain {
	/// The pallet on the chain `genesis`, read through `chain` and written
	/// with extrinsics `extrinsics` builds.
	pub fn new(chain: ChainRuntime, extrinsics: Arc<ExtrinsicService>, genesis: [u8; 32]) -> Self {
		Self { chain, extrinsics, genesis: H256(genesis) }
	}

	/// The bucket `account` is a member of, the first when there are several.
	pub async fn bucket_of(&self, account: [u8; 32]) -> Result<Option<u64>, ChainError> {
		let buckets: Option<Vec<u64>> =
			self.fetch("MemberBuckets", vec![account_value(account)]).await?;
		Ok(buckets.and_then(|buckets| buckets.first().copied()))
	}

	/// The agreement between `bucket_id` and its primary provider.
	pub async fn agreement(&self, bucket_id: u64) -> Result<Option<Agreement>, ChainError> {
		let bucket: Option<BucketRecord> =
			self.fetch("Buckets", vec![Value::u128(bucket_id.into())]).await?;
		let Some(provider) = bucket.and_then(|bucket| bucket.primary_providers.first().cloned())
		else {
			return Ok(None);
		};
		let keys = vec![Value::u128(bucket_id.into()), account_value(provider.0)];
		let agreement: Option<AgreementRecord> = self.fetch("StorageAgreements", keys).await?;
		Ok(agreement.map(|AgreementRecord { max_bytes, expires_at }| Agreement {
			provider: provider.0,
			max_bytes,
			expires_at,
		}))
	}

	/// The on-chain settings of `provider`, or `None` when it is not
	/// registered.
	pub async fn provider_settings(
		&self,
		provider: [u8; 32],
	) -> Result<Option<ProviderSettings>, ChainError> {
		let info: Option<ProviderRecord> =
			self.fetch("Providers", vec![account_value(provider)]).await?;
		Ok(info.map(|ProviderRecord { settings }| {
			let ProviderSettingsRecord { price_per_byte, min_duration, max_duration } = settings;
			ProviderSettings { price_per_byte, min_duration, max_duration }
		}))
	}

	/// The agreement nonce `account` signs its next terms with.
	pub async fn agreement_nonce(&self, account: [u8; 32]) -> Result<u64, ChainError> {
		let nonce: Option<u64> =
			self.fetch("AgreementNonces", vec![account_value(account)]).await?;
		Ok(nonce.unwrap_or(0))
	}

	/// The current anchor block and the time per block.
	pub async fn clock(&self) -> Result<AnchorClock, ChainError> {
		let client = self.client().await?;
		let call = |function: &'static str| {
			let client = &client;
			async move {
				client
					.runtime_apis()
					.call_raw(&format!("{RUNTIME_API}_{function}"), None)
					.await
					.map_err(unavailable)
			}
		};
		let block = u32::decode(&mut call("current_anchor_block").await?.as_slice())
			.map_err(|error| unexpected(&format!("current_anchor_block: {error}")))?;
		let block_time_millis =
			u64::decode(&mut call("anchor_block_time_millis").await?.as_slice())
				.map_err(|error| unexpected(&format!("anchor_block_time_millis: {error}")))?;
		Ok(AnchorClock { block, block_time_millis })
	}

	/// Redeem `terms` from `provider` for a new private bucket owned by `key`.
	pub async fn create_bucket(
		&self,
		key: &RemoteStorageKey,
		provider: [u8; 32],
		terms: &SignedTerms,
	) -> Result<(), ChainError> {
		let terms_value = Value::named_composite([
			("owner", account_value(key.account_id())),
			("max_bytes", Value::u128(terms.max_bytes.into())),
			("duration", Value::u128(terms.duration.into())),
			("price_per_byte", Value::u128(terms.price_per_byte)),
			("valid_until", Value::u128(terms.valid_until.into())),
			("nonce", Value::u128(terms.nonce.into())),
			("bucket", Value::unnamed_variant("New", [])),
			("replica_params", Value::unnamed_variant("None", [])),
		]);
		let call = subxt::dynamic::tx(
			PALLET,
			"create_bucket_with_primary",
			vec![
				account_value(provider),
				terms_value,
				signature_value(&terms.signature),
				Value::unnamed_variant("Private", []),
			],
		);
		self.submit(key, call).await
	}

	/// Apply `changes` to the agreement of `bucket_id` with `provider`, in
	/// order and all or none, paying at most `max_payment` for each.
	pub async fn change_agreement(
		&self,
		key: &RemoteStorageKey,
		bucket_id: u64,
		provider: [u8; 32],
		changes: &[AgreementChange],
		max_payment: u128,
	) -> Result<(), ChainError> {
		let calls: Vec<Value> = changes
			.iter()
			.map(|change| {
				let (name, amount) = match *change {
					AgreementChange::Extend { duration } => {
						("extend_agreement", ("additional_duration", u128::from(duration)))
					},
					AgreementChange::TopUp { bytes } => {
						("top_up_agreement", ("additional_bytes", u128::from(bytes)))
					},
				};
				let call = Value::named_variant(
					name,
					[
						("bucket_id", Value::u128(bucket_id.into())),
						("provider", account_value(provider)),
						(amount.0, Value::u128(amount.1)),
						("max_payment", Value::u128(max_payment)),
					],
				);
				Value::unnamed_variant(PALLET, [call])
			})
			.collect();
		let call =
			subxt::dynamic::tx("Utility", "batch_all", vec![Value::unnamed_composite(calls)]);
		self.submit(key, call).await
	}

	/// Record `commitment`, signed by `provider`, as the bucket's on-chain
	/// snapshot.
	pub async fn checkpoint(
		&self,
		key: &RemoteStorageKey,
		bucket_id: u64,
		commitment: &Commitment,
		provider: [u8; 32],
		signature: &MultiSignature,
	) -> Result<(), ChainError> {
		let commitment = Value::named_composite([
			("mmr_root", Value::from_bytes(commitment.mmr_root.as_bytes())),
			("start_seq", Value::u128(commitment.start_seq.into())),
			("leaf_count", Value::u128(commitment.leaf_count.into())),
		]);
		let signatures = Value::unnamed_composite([Value::unnamed_composite([
			account_value(provider),
			signature_value(signature),
		])]);
		let call = subxt::dynamic::tx(
			PALLET,
			"checkpoint",
			vec![Value::u128(bucket_id.into()), commitment, signatures],
		);
		self.submit(key, call).await
	}

	/// Sign `call` with `key`, submit it, and wait until a finalized block
	/// includes it and it dispatched successfully. Reads are at the finalized
	/// head, so a change is visible to them once this returns.
	async fn submit(
		&self,
		key: &RemoteStorageKey,
		call: subxt::tx::DynamicPayload<Vec<Value>>,
	) -> Result<(), ChainError> {
		let signer = key.signer();
		let extrinsic = self
			.extrinsics
			.build_mortal_extrinsic(self.genesis)
			.with_call(call)
			.with_signer(&signer)
			.build()
			.await
			.map_err(unavailable)?
			.extrinsic;
		let mut events = self
			.chain
			.submit_and_watch(self.genesis, &extrinsic)
			.await
			.map_err(unavailable)?;
		while let Some(event) = events.next().await {
			let block = match event {
				WatchEvent::InFinalizedBlock(block) => block,
				WatchEvent::InBestBlock(_) | WatchEvent::NoLongerInBestBlock => continue,
				// The node and the runtime name an unpaid fee or charge only in text.
				WatchEvent::Invalid(reason) if reason.contains("Inability to pay") => {
					return Err(ChainError::Unpayable(reason));
				},
				WatchEvent::Invalid(reason) => return Err(ChainError::Invalid(reason)),
				WatchEvent::Dropped(reason) | WatchEvent::Error(reason) => {
					return Err(ChainError::Unavailable { reason });
				},
			};
			let number = self
				.chain
				.block_number(self.genesis, block)
				.await
				.map_err(unavailable)?
				.ok_or_else(|| unexpected("the including block is unknown"))?;
			let at = crate::chain::HashAndNumber { hash: block, number };
			return match self.chain.dispatch_outcome(self.genesis, at, extrinsic.hash()).await {
				Ok(Some(DispatchOutcome::Succeeded)) => Ok(()),
				Ok(Some(DispatchOutcome::Failed(error)))
					if error.contains("InsufficientBalance") ||
						error.contains("FundsUnavailable") =>
				{
					Err(ChainError::Unpayable(error))
				},
				Ok(Some(DispatchOutcome::Failed(error))) => Err(ChainError::Failed(error)),
				Ok(None) => Err(unexpected("the including block does not contain the extrinsic")),
				Err(error) => Err(unavailable(error)),
			};
		}
		Err(ChainError::Unavailable { reason: "the watch ended before inclusion".to_string() })
	}

	/// The storage entry `entry` of the pallet at `keys`, at the finalized
	/// head, decoded as `T`.
	async fn fetch<T: DecodeAsType>(
		&self,
		entry: &str,
		keys: Vec<Value>,
	) -> Result<Option<T>, ChainError> {
		let client = self.client().await?;
		let address = subxt::dynamic::storage::<Vec<Value>, T>(PALLET, entry);
		let Some(value) = client.storage().try_fetch(address, keys).await.map_err(unavailable)?
		else {
			return Ok(None);
		};
		value
			.decode()
			.map(Some)
			.map_err(|error| unexpected(&format!("{entry}: {error}")))
	}

	async fn client(
		&self,
	) -> Result<subxt::client::OnlineClientAtBlock<subxt::SubstrateConfig>, ChainError> {
		let storage: &dyn WatchedStorage = &self.chain;
		storage.client_at_finalized_head(self.genesis).await.map_err(unavailable)
	}
}

fn unavailable(error: impl core::fmt::Display) -> ChainError {
	ChainError::Unavailable { reason: error.to_string() }
}

fn unexpected(reason: &str) -> ChainError {
	ChainError::Unexpected { reason: reason.to_string() }
}

fn account_value(account: [u8; 32]) -> Value {
	Value::from_bytes(account)
}

fn signature_value(signature: &MultiSignature) -> Value {
	let (variant, bytes) = match signature {
		MultiSignature::Ed25519(bytes) => ("Ed25519", bytes.to_vec()),
		MultiSignature::Sr25519(bytes) => ("Sr25519", bytes.to_vec()),
		MultiSignature::Ecdsa(bytes) => ("Ecdsa", bytes.to_vec()),
	};
	Value::unnamed_variant(variant, [Value::from_bytes(bytes)])
}

/// The fields of a `Buckets` entry the host reads.
#[derive(DecodeAsType)]
struct BucketRecord {
	primary_providers: Vec<AccountId32>,
}

/// The fields of a `StorageAgreements` entry the host reads.
#[derive(DecodeAsType)]
struct AgreementRecord {
	max_bytes: u64,
	expires_at: u32,
}

/// The fields of a `Providers` entry the host reads.
#[derive(DecodeAsType)]
struct ProviderRecord {
	settings: ProviderSettingsRecord,
}

/// The fields of a provider's settings the host reads.
#[derive(DecodeAsType)]
struct ProviderSettingsRecord {
	price_per_byte: u128,
	min_duration: u32,
	max_duration: u32,
}
