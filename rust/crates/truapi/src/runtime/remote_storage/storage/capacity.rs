//! [`CapacityStorage`]: a product's bucket on Capacity, its agreement, and its
//! checkpoints.

use std::sync::Arc;

use parity_scale_codec::Encode;
use tracing::{debug, warn};
use truapi::{CallError, latest};

use super::host_failure;
use crate::{
	logging::Account,
	platform::{CoreStorageKey, ProductContext, RemoteStorageHost, RemoteStoragePlanReview},
	runtime::{
		remote_storage::{
			capacity::CapacityBackend,
			chain::{AgreementChange, CapacityChain, ChainError},
			cipher::BlobCipher,
			key::RemoteStorageKey,
			plan::{PlanError, PlanSteps, PlanTarget, funded_until, plan_steps},
			provider::{ProviderClient, ProviderError, SignedCommitment, SignedTerms, TermsRequest},
			tree::Tree,
		},
		services::RuntimeServices,
	},
	unix_time::{current_unix_millis, current_unix_secs},
};

/// How long the quote of a plan for a live bucket holds, in seconds. No terms
/// are signed for it, and its price only falls as time passes unless the
/// provider raises its price on chain.
const LIVE_QUOTE_VALIDITY_SECS: u64 = 60;

/// A plan's steps and price.
struct Priced {
	steps: PlanSteps,
	/// The provider of the bucket, or the one a new bucket opens with.
	provider: [u8; 32],
	/// The terms a new bucket opens with.
	terms: Option<SignedTerms>,
	price: u128,
	/// When a smaller plan takes effect, in seconds since the Unix epoch.
	/// `None` for a plan that takes effect now.
	starts_at: Option<u64>,
	/// Until when the price holds, in seconds since the Unix epoch.
	valid_until: u64,
}

/// Why a plan could not be priced.
#[derive(Clone)]
#[must_use]
enum PriceFailure {
	/// The target has fewer bytes than the bucket holds.
	BelowUsage,
	/// No provider offers the target within the price the product accepts.
	NotAvailable {
		/// The furthest end the plan could have for these bytes, in seconds
		/// since the Unix epoch, or `None` if nothing fits.
		latest_funded_until: Option<u64>,
	},
	/// The target cannot be reached, for this reason.
	Unknown(String),
	/// The chain could not be read.
	Chain(ChainError),
}

impl From<ChainError> for PriceFailure {
	fn from(error: ChainError) -> Self {
		Self::Chain(error)
	}
}

/// One product's bucket, reached as the account that owns it. The bucket is
/// `None` until the product's first paid plan opens it.
pub struct CapacityStorage {
	services: Arc<RuntimeServices>,
	product: ProductContext,
	host: Arc<dyn RemoteStorageHost>,
	client: ProviderClient,
	chain: CapacityChain,
	cipher: BlobCipher,
	bucket_id: Option<u64>,
}

impl CapacityStorage {
	/// The bucket `key`'s account owns, reached through `host`, or `None`
	/// when the stack names no Capacity chain and provider.
	pub async fn open(
		services: &Arc<RuntimeServices>,
		product: &ProductContext,
		host: Arc<dyn RemoteStorageHost>,
		key: RemoteStorageKey,
	) -> Result<Option<Self>, ChainError> {
		let Some(endpoint) = services.stack().remote_storage().cloned() else {
			return Ok(None);
		};
		let chain = CapacityChain::new(
			services.chain.clone(),
			services.extrinsics.clone(),
			endpoint.genesis,
		);
		let bucket_id = chain.bucket_of(key.account_id()).await?;
		let cipher = BlobCipher::new(*key.encryption_key());
		let client = ProviderClient::new(host.clone(), endpoint.provider_url, key);
		Ok(Some(Self {
			services: services.clone(),
			product: product.clone(),
			host,
			client,
			chain,
			cipher,
			bucket_id,
		}))
	}

	/// The product's bucket, once it has one.
	pub fn bucket_id(&self) -> Option<u64> {
		self.bucket_id
	}

	/// The bucket's backend.
	pub fn backend(&self, bucket_id: u64) -> CapacityBackend<'_> {
		CapacityBackend::new(&self.client, bucket_id)
	}

	/// The product's cipher.
	pub fn cipher(&self) -> &BlobCipher {
		&self.cipher
	}

	/// Whether the bucket can take `length` more bytes: its agreement is live
	/// and has room. `Ok(false)` without a bucket or agreement.
	pub async fn has_room(&self, bucket_id: u64, used_bytes: u64, length: u64) -> Result<bool, ChainError> {
		let Some(agreement) = self.chain.agreement(bucket_id).await? else {
			return Ok(false);
		};
		let clock = self.chain.clock().await?;
		Ok(clock.block < agreement.expires_at &&
			used_bytes.saturating_add(length) <= agreement.max_bytes)
	}

	/// The product's current plan, or `None` when it has none.
	pub async fn plan(
		&self,
	) -> Result<Option<latest::RemoteStoragePlan>, CallError<latest::GenericError>> {
		let unknown = |error: &dyn core::fmt::Display| {
			CallError::Domain(latest::GenericError { reason: error.to_string() })
		};
		let Some(bucket_id) = self.bucket_id else {
			return Ok(None);
		};
		let Some(agreement) = self.chain.agreement(bucket_id).await.map_err(host_failure)? else {
			return Ok(None);
		};
		let settings = self
			.chain
			.provider_settings(agreement.provider)
			.await
			.map_err(host_failure)?
			.ok_or_else(|| unknown(&"the bucket's provider is not registered"))?;
		let clock = self.chain.clock().await.map_err(host_failure)?;
		let backend = self.backend(bucket_id);
		let tree = Tree::new(&backend, &self.cipher);
		let used_bytes = tree.load_root().await.map_err(|error| unknown(&error))?.head.used_bytes;
		let file_bytes = tree.file_bytes().await.map_err(|error| unknown(&error))?;
		let state = if clock.block < agreement.expires_at {
			latest::RemoteStoragePlanState::Funded
		} else {
			latest::RemoteStoragePlanState::Lapsed
		};
		Ok(Some(latest::RemoteStoragePlan {
			bytes: agreement.max_bytes,
			used_bytes,
			file_bytes,
			price: settings.price_of(agreement.max_bytes, settings.min_duration),
			funded_until: funded_until(&clock, current_unix_secs(), agreement.expires_at),
			renews: false,
			state,
			next: None,
		}))
	}

	/// The price of the plan `request` asks for, without prompting or paying.
	pub async fn quote_plan(
		&self,
		request: latest::RemoteStorageQuotePlanRequest,
	) -> Result<latest::RemoteStorageQuote, CallError<latest::RemoteStorageQuotePlanError>> {
		use latest::RemoteStorageQuotePlanError as Error;

		let target = PlanTarget { bytes: request.bytes, funded_until: request.funded_until };
		let priced = self.price(&target, request.max_price).await.map_err(|failure| match failure {
			PriceFailure::BelowUsage => CallError::Domain(Error::BelowUsage),
			PriceFailure::NotAvailable { latest_funded_until } => {
				CallError::Domain(Error::NotAvailable { latest_funded_until })
			},
			PriceFailure::Unknown(reason) => CallError::Domain(Error::Unknown { reason }),
			PriceFailure::Chain(error) => host_failure(error),
		})?;
		Ok(latest::RemoteStorageQuote {
			price: priced.price,
			starts_at: priced.starts_at,
			valid_until: priced.valid_until,
		})
	}

	/// Reach the plan `request` asks for, once the user approves its price.
	pub async fn set_plan(
		mut self,
		request: latest::RemoteStorageSetPlanRequest,
	) -> Result<latest::RemoteStorageSetPlanResponse, CallError<latest::RemoteStorageSetPlanError>>
	{
		use latest::RemoteStorageSetPlanError as Error;

		let unknown = |reason: String| CallError::Domain(Error::Unknown { reason });
		let target = PlanTarget { bytes: request.bytes, funded_until: request.funded_until };
		let Priced { steps, provider, terms, price, .. } =
			self.price(&target, request.max_price).await.map_err(|failure| match failure {
				PriceFailure::BelowUsage => CallError::Domain(Error::BelowUsage),
				PriceFailure::NotAvailable { latest_funded_until } => {
					CallError::Domain(Error::NotAvailable { latest_funded_until })
				},
				PriceFailure::Unknown(reason) => unknown(reason),
				PriceFailure::Chain(error) => host_failure(error),
			})?;
		if matches!(steps, PlanSteps::Deferred { .. }) {
			return Err(unknown("a plan with fewer bytes is not supported yet".to_string()));
		}
		if price > request.max_price {
			return Err(CallError::Domain(Error::PriceExceeded { quoted: price }));
		}
		if price > 0 {
			let review = RemoteStoragePlanReview {
				product: self.product.clone(),
				bytes: request.bytes,
				funded_until: request.funded_until,
				price,
			};
			let approved = self
				.host
				.confirm_plan(review)
				.await
				.map_err(|error| CallError::HostFailure { reason: error.reason })?;
			if !approved {
				return Err(CallError::Domain(Error::Declined));
			}
		}
		let key = self.client.key();
		let chain_error = |error: ChainError| match error {
			ChainError::Unpayable(_) => CallError::Domain(Error::InsufficientFunds),
			error => unknown(error.to_string()),
		};
		match steps {
			PlanSteps::NewBucket { .. } => {
				// Nothing funds the account yet but a transfer to it, which needs
				// its address. Debug lines stay on the device.
				debug!(
					account = %Account::new(&key.account_id()).in_full(),
					"opening a remote storage bucket"
				);
				let terms = terms.expect("a new bucket is priced from signed terms");
				self.services.remote_storage.forget_terms(key.account_id());
				self.chain.create_bucket(key, provider, &terms).await.map_err(chain_error)?;
				let bucket_id = self
					.chain
					.bucket_of(key.account_id())
					.await
					.map_err(host_failure)?
					.ok_or_else(|| unknown("the new bucket is not on chain".to_string()))?;
				self.bucket_id = Some(bucket_id);
			},
			PlanSteps::Change { changes } if !changes.is_empty() => {
				let bucket_id = self.bucket_id.expect("a live agreement has a bucket");
				let max_payment = changes.iter().map(|change| change.price).max().unwrap_or(0);
				let changes: Vec<AgreementChange> =
					changes.iter().map(|change| change.change).collect();
				self.chain
					.change_agreement(key, bucket_id, provider, &changes, max_payment)
					.await
					.map_err(chain_error)?;
			},
			PlanSteps::Change { .. } | PlanSteps::Deferred { .. } => {},
		}
		let plan = self
			.plan()
			.await
			.map_err(|error| error.map_domain(|error| Error::Unknown { reason: error.reason }))?
			.ok_or_else(|| unknown("the plan is not on chain".to_string()))?;
		Ok(latest::RemoteStorageSetPlanResponse { plan, price })
	}

	/// What reaching `target` takes and costs. For a product with no bucket,
	/// the price comes from terms the provider signed, which are kept until
	/// they expire so that `set_plan` for the same target reuses them.
	///
	/// A `max_price` of 0 accepts free storage only, so a target with a price
	/// is not available then.
	async fn price(&self, target: &PlanTarget, max_price: u128) -> Result<Priced, PriceFailure> {
		let unavailable = PriceFailure::NotAvailable { latest_funded_until: None };
		let agreement = match self.bucket_id {
			Some(bucket_id) => self.chain.agreement(bucket_id).await?,
			None => None,
		};
		let provider = match &agreement {
			Some(agreement) => agreement.provider,
			None => self.client.provider_account().await.map_err(|_| unavailable.clone())?,
		};
		let settings =
			self.chain.provider_settings(provider).await?.ok_or_else(|| unavailable.clone())?;
		let clock = self.chain.clock().await?;
		let used_bytes = match self.bucket_id {
			Some(bucket_id) => {
				let backend = self.backend(bucket_id);
				Tree::new(&backend, &self.cipher)
					.load_root()
					.await
					.map_err(|error| PriceFailure::Unknown(error.to_string()))?
					.head
					.used_bytes
			},
			None => 0,
		};
		let now = current_unix_secs();
		let steps = plan_steps(agreement.as_ref(), &settings, &clock, now, used_bytes, target)
			.map_err(|error| match error {
				PlanError::BelowUsage => PriceFailure::BelowUsage,
				PlanError::DurationOutOfRange { max_blocks, .. } => PriceFailure::NotAvailable {
					latest_funded_until: Some(funded_until(
						&clock,
						now,
						clock.block.saturating_add(max_blocks),
					)),
				},
				error => PriceFailure::Unknown(error.to_string()),
			})?;
		if max_price == 0 && steps.price() > 0 {
			return Err(unavailable);
		}
		let starts_at = match (&steps, &agreement) {
			(PlanSteps::Deferred { .. }, Some(agreement)) => {
				Some(funded_until(&clock, now, agreement.expires_at))
			},
			_ => None,
		};
		let PlanSteps::NewBucket { max_bytes, duration, .. } = steps else {
			let price = steps.price();
			let valid_until = now.saturating_add(LIVE_QUOTE_VALIDITY_SECS);
			return Ok(Priced { steps, provider, terms: None, price, starts_at, valid_until });
		};

		let owner = self.client.key().account_id();
		let nonce = self.chain.agreement_nonce(owner).await?;
		let quoted = self.services.remote_storage.quoted_terms(owner, target);
		let terms = match quoted
			.filter(|terms| terms.nonce == nonce && clock.block < terms.valid_until)
		{
			Some(terms) => terms,
			None => {
				let request = TermsRequest {
					max_bytes,
					duration,
					price_per_byte: settings.price_per_byte,
					nonce,
				};
				let terms = self.client.negotiate(&request).await.map_err(|_| unavailable)?;
				self.services.remote_storage.keep_terms(owner, *target, terms.clone());
				terms
			},
		};
		let price = terms.price();
		let valid_until = funded_until(&clock, now, terms.valid_until);
		Ok(Priced { steps, provider, terms: Some(terms), price, starts_at, valid_until })
	}

	/// Keep the provider's commitment over the last write, and checkpoint the
	/// bucket when it is due. The checkpoint runs in the background, so a
	/// write does not wait for the chain.
	pub async fn after_write(self, bucket_id: u64, commitment: Option<SignedCommitment>) {
		let Some(commitment) = commitment else {
			return;
		};
		let key = CoreStorageKey::RemoteStorageCommitment {
			product_id: self.product.product_id.clone(),
			bucket_id,
		};
		if let Err(error) =
			self.services.platform.write_core_storage(key, commitment.encode()).await
		{
			warn!(reason = %error.reason, "could not keep a remote storage commitment");
		}
		if !self.services.remote_storage.record_write(bucket_id, current_unix_millis()) {
			return;
		}
		let spawner = self.services.spawner.clone();
		spawner.spawn(async move {
			match self.checkpoint(bucket_id).await {
				Ok(()) => debug!(bucket_id, "checkpointed a remote storage bucket"),
				Err(error) => warn!(%error, bucket_id, "remote storage checkpoint failed"),
			}
		});
	}

	/// Record the bucket's current commitment on chain. A checkpoint older
	/// than the one on chain is rejected, so a race between devices loses
	/// nothing.
	async fn checkpoint(&self, bucket_id: u64) -> Result<(), CheckpointError> {
		let agreement =
			self.chain.agreement(bucket_id).await?.ok_or(ChainError::Unexpected {
				reason: "the bucket has no agreement".to_string(),
			})?;
		let signed = self.client.checkpoint_signature(bucket_id).await?;
		self.chain
			.checkpoint(
				self.client.key(),
				bucket_id,
				&signed.commitment,
				agreement.provider,
				&signed.signature,
			)
			.await?;
		Ok(())
	}

	/// Whether the bucket's agreement has lapsed.
	pub async fn lapsed(&self, bucket_id: u64) -> Result<bool, ChainError> {
		let agreement = self.chain.agreement(bucket_id).await?;
		let clock = self.chain.clock().await?;
		Ok(!matches!(agreement, Some(agreement) if clock.block < agreement.expires_at))
	}
}

/// Why a background checkpoint failed.
#[derive(Debug, derive_more::Display, derive_more::Error, derive_more::From)]
enum CheckpointError {
	/// The chain read or submission failed.
	Chain(ChainError),
	/// The provider would not sign the commitment.
	Provider(ProviderError),
}
