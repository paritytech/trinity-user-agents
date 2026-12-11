//! Durable transactions products hand over through `Signing`: calls the host
//! builds, signs and retries, and transactions the product signed, which the
//! host only tracks. Each one carries the product's name for it, a group and
//! a key, which `product_durable_tx` holds over the ledger.
//! [`with_product_transactions`] serves a product domain on each chain of
//! [`ProductDomains`], and [`ProductTransactions`] registers and reads.

mod dao;
mod domains;
mod group;
mod limits;
mod params;
mod policy;
mod refusal;
mod signer;
#[cfg(test)]
pub(crate) mod testing;

use std::sync::Arc;

use futures::stream::{BoxStream, StreamExt};
use subxt::{
	tx::Signer,
	utils::{AccountId32, H256},
};
use truapi::latest::{
	DurableGroup, DurableTransactionName, HostCreateAndSubmitTransactionError,
	HostCreateAndSubmitTransactionRequest, HostDurableGroupError, HostDurableListError,
	HostSubmitTransactionError, HostSubmitTransactionRequest, ProductAccountId,
	TransactionOrigin,
};

pub use domains::{ProductDomains, with_product_transactions};
pub use group::ProductTransactionGroupId;
pub use signer::ProductSigner;

use self::{
	group::durable_group,
	limits::{check_name, check_retry_rules},
	params::{ProductCallOriginParams, ProductCallParams},
	refusal::RegistrationRefusal,
};
use crate::{
	ProductId,
	chain::{
		BlockBackend, ChainHeads, DecodedCall, EncodedExtrinsic, ExtrinsicService, MortalExtrinsic,
	},
	durable::{
		DeferredSubmission, DomainId, DurableRequest, DurableSubmission, DurableTxEngine,
		RegistrationError,
	},
	stream_extensions::StreamExtensions,
	store::{Db, DbError},
	unix_time::current_unix_millis,
};

/// What [`ProductTransactions`] registers and reads through.
pub struct ProductTransactionsDeps {
	/// The core database, which holds the ledger and the products' names.
	pub db: Db,
	/// The engine the transactions are registered with.
	pub engine: Arc<DurableTxEngine>,
	/// The chains products register transactions on.
	pub domains: ProductDomains,
	/// The account a call's origin derives at registration.
	pub signer: Arc<dyn ProductSigner>,
	/// The metadata calls and signed transactions are decoded against.
	pub extrinsics: Arc<ExtrinsicService>,
	/// The best block a signed transaction's era is read at.
	pub heads: Arc<dyn ChainHeads>,
	/// The hash of a signed transaction's birth block.
	pub blocks: Arc<dyn BlockBackend>,
}

/// Registers products' durable transactions and reads their groups. Every
/// method serves one product, the caller, which sees only its own names.
pub struct ProductTransactions {
	deps: ProductTransactionsDeps,
}

/// A call that passed every check but the user's confirmation.
pub struct PreparedCall {
	product: ProductId,
	name: DurableTransactionName,
	domain: DomainId,
	call: DecodedCall,
	params: ProductCallParams,
}

impl PreparedCall {
	/// The call, decoded against the metadata it was checked with, for the
	/// confirmation to show.
	pub fn call(&self) -> &DecodedCall {
		&self.call
	}
}

impl ProductTransactions {
	/// The service over `deps`.
	pub fn new(deps: ProductTransactionsDeps) -> Self {
		Self { deps }
	}

	/// Checks a call `product` hands over, in order: the chain, the name is
	/// unused, the live limit, the call decodes, then the name and the retry
	/// rules fit. Registers nothing.
	pub async fn prepare_call(
		&self,
		product: &ProductId,
		request: HostCreateAndSubmitTransactionRequest,
	) -> Result<PreparedCall, HostCreateAndSubmitTransactionError> {
		let domain = self.product_domain(request.genesis_hash).ok_or(
			HostCreateAndSubmitTransactionError::UnsupportedChain,
		)?;
		self.check_registrable(product, &request.name).await?;
		let call = self.decode_call(request.genesis_hash, &request.call_data).await?;
		check_name(&request.name).map_err(invalid_call)?;
		check_retry_rules(&request.retry_rules, current_unix_millis()).map_err(invalid_call)?;
		let TransactionOrigin::ProductAccount(origin) = request.origin;
		let resolved_at_registration = self.origin_account(&origin)?;
		let origin =
			ProductCallOriginParams::ProductAccount { requested: origin, resolved_at_registration };
		let params = ProductCallParams::new(origin, request.call_data, request.retry_rules);
		Ok(PreparedCall { product: product.clone(), name: request.name, domain, call, params })
	}

	/// Registers a call the user confirmed. The write checks the name and the
	/// live limit again, so a concurrent registration cannot pass both.
	pub async fn register_call(
		&self,
		call: PreparedCall,
	) -> Result<(), HostCreateAndSubmitTransactionError> {
		let PreparedCall { product, name, domain, params, .. } = call;
		let submission = DeferredSubmission::independent(params.into());
		let request = DurableRequest::deferred(domain, None, vec![submission])
			.expect("a request of one call is not empty");
		Ok(self.register(request, product, name).await?)
	}

	/// Registers a transaction `product` signed, after checking, in order:
	/// the chain, the name is unused, the live limit, the bytes decode, the
	/// era is mortal, then the name fits.
	pub async fn register_signed(
		&self,
		product: &ProductId,
		request: HostSubmitTransactionRequest,
	) -> Result<(), HostSubmitTransactionError> {
		let domain = self
			.product_domain(request.genesis_hash)
			.ok_or(HostSubmitTransactionError::UnsupportedChain)?;
		self.check_registrable(product, &request.name).await?;
		let extrinsic = self.decode_signed_tx(request.genesis_hash, request.transaction).await?;
		check_name(&request.name).map_err(|field| HostSubmitTransactionError::InvalidRequest {
			reason: field.to_string(),
		})?;
		let submission = DurableSubmission { extrinsic, plan: None };
		let durable = DurableRequest::presigned(domain, None, vec![submission])
			.expect("a request of one transaction is not empty");
		Ok(self.register(durable, product.clone(), request.name).await?)
	}

	/// Every transaction of `product`'s group `group_id`.
	pub async fn query_group(
		&self,
		product: &ProductId,
		group_id: &ProductTransactionGroupId,
	) -> Result<DurableGroup, HostDurableGroupError> {
		let (product, group_id) = (product.clone(), group_id.clone());
		let states = self.deps.db.read(move |conn| dao::group(conn, &product, &group_id)).await;
		states.map_err(group_read_error).and_then(durable_group)
	}

	/// [`Self::query_group`], and again after every change. The first error,
	/// such as a group that does not exist, ends the stream.
	pub fn observe_group(
		&self,
		product: ProductId,
		group_id: ProductTransactionGroupId,
	) -> BoxStream<'static, Result<DurableGroup, HostDurableGroupError>> {
		dao::observe_group(&self.deps.db, product, group_id)
			.map(|states| states.map_err(group_read_error).and_then(durable_group))
			.take_until_inclusive(Result::is_err)
	}

	/// `product`'s group ids, in the order of each group's first
	/// transaction.
	pub async fn list_groups(
		&self,
		product: &ProductId,
	) -> Result<Vec<ProductTransactionGroupId>, HostDurableListError> {
		let product = product.clone();
		let group_ids = self.deps.db.read(move |conn| dao::group_ids(conn, &product)).await;
		group_ids.map_err(|error| HostDurableListError::Unknown { reason: error.to_string() })
	}

	/// Removes `product`'s groups. Its transactions that are still live run
	/// on, unnamed.
	pub async fn forget_product(&self, product: &ProductId) -> Result<(), DbError> {
		let product = product.clone();
		self.deps.db.write(move |tx| dao::forget(tx, &product)).await
	}

	fn product_domain(&self, genesis_hash: [u8; 32]) -> Option<DomainId> {
		self.deps.domains.domain(H256(genesis_hash))
	}

	/// Checks, before the write, that `product` may register `name`.
	async fn check_registrable(
		&self,
		product: &ProductId,
		name: &DurableTransactionName,
	) -> Result<(), RegistrationRefusal> {
		let (product, name) = (product.clone(), name.clone());
		let checked =
			self.deps.db.read(move |conn| Ok(refusal::check_registrable(conn, &product, &name))).await;
		checked?
	}

	/// Registers `request` as `product`'s `name`, after checking again in the
	/// same write that `product` may.
	async fn register(
		&self,
		request: DurableRequest<RegistrationRefusal>,
		product: ProductId,
		name: DurableTransactionName,
	) -> Result<(), RegistrationError<RegistrationRefusal>> {
		let register_name = move |tx: &rusqlite::Transaction<'_>, ids: &[_]| {
			refusal::check_registrable(tx, &product, &name)?;
			let [id] = ids else { unreachable!("one transaction registers one row, got {ids:?}") };
			Ok(dao::insert(tx, &product, &name, *id)?)
		};
		self.deps.engine.execute_with(request, register_name).await.map(|_| ())
	}

	/// `call_data` decoded against the metadata the chain's attempts are
	/// built with.
	async fn decode_call(
		&self,
		genesis_hash: [u8; 32],
		call_data: &[u8],
	) -> Result<DecodedCall, HostCreateAndSubmitTransactionError> {
		let metadata = self.deps.extrinsics.build_metadata(H256(genesis_hash)).await.map_err(
			|error| HostCreateAndSubmitTransactionError::ChainUnavailable {
				reason: error.to_string(),
			},
		)?;
		DecodedCall::decode(&metadata, call_data).map_err(|error| {
			tracing::debug!(%error, "a product's call does not decode");
			HostCreateAndSubmitTransactionError::FailedToDecode
		})
	}

	/// The account `origin` derives, which signs every attempt.
	fn origin_account(
		&self,
		origin: &ProductAccountId,
	) -> Result<AccountId32, HostCreateAndSubmitTransactionError> {
		let signer = self.deps.signer.product_signer(origin).map_err(|error| {
			tracing::debug!(%error, "a product call's origin has no signer");
			HostCreateAndSubmitTransactionError::PermissionDenied
		})?;
		Ok(signer.account_id())
	}

	/// The signed transaction `bytes`, with the era it was signed with.
	async fn decode_signed_tx(
		&self,
		genesis_hash: [u8; 32],
		bytes: Vec<u8>,
	) -> Result<MortalExtrinsic, HostSubmitTransactionError> {
		let genesis = H256(genesis_hash);
		let metadata = self.deps.extrinsics.build_metadata(genesis).await.map_err(|error| {
			HostSubmitTransactionError::Unknown { reason: error.to_string() }
		})?;
		let deps = &self.deps;
		EncodedExtrinsic::new(bytes)
			.into_mortal(genesis, &metadata, deps.heads.as_ref(), deps.blocks.as_ref())
			.await
			.map_err(refusal::signed_transaction_error)
	}
}

fn invalid_call(field: limits::InvalidField) -> HostCreateAndSubmitTransactionError {
	HostCreateAndSubmitTransactionError::InvalidRequest { reason: field.to_string() }
}

fn group_read_error(error: DbError) -> HostDurableGroupError {
	HostDurableGroupError::Unknown { reason: error.to_string() }
}

#[cfg(test)]
mod tests;
