//! The `Signing` calls over a product's durable transactions, which a host
//! serves only once its durable engine runs: a signing host outside the
//! browser.

use futures::StreamExt;
use truapi::{CallContext, CallError, Subscription, latest};

use crate::{
	product_transactions::ProductTransactionGroupId,
	runtime::{
		AccountHolder, ProductRuntimeHost, authority::AuthorityError,
		review_content::ProductCallDescription,
	},
};

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// Checks that the caller may use the call's origin, has the product
	/// domain check the call, asks the user to confirm it and registers it.
	pub async fn confirm_and_register_call(
		&self,
		cx: &CallContext,
		request: latest::HostCreateAndSubmitTransactionRequest,
	) -> Result<(), CallError<latest::HostCreateAndSubmitTransactionError>> {
		let transactions = self.connection.product_transactions()?;
		let request = self.connection.serve(request)?.into_inner();
		let session = self.accounts.current_session().ok_or(CallError::Domain(
			latest::HostCreateAndSubmitTransactionError::PermissionDenied,
		))?;
		let latest::TransactionOrigin::ProductAccount(origin) = request.origin.clone();
		self.require_origin_access(cx, &origin).await?;
		let product = &self.connection.product.product_id;
		let prepared = transactions.prepare_call(product, request).await.map_err(CallError::Domain)?;
		let description = ProductCallDescription::new(prepared.call());
		self.accounts
			.confirm_product_call(&session, cx, &origin, &description)
			.await
			.map_err(product_call_error)?;
		transactions.register_call(prepared).await.map_err(CallError::Domain)
	}

	/// Registers a transaction the caller signed, once a user is signed in.
	pub async fn register_signed_transaction(
		&self,
		request: latest::HostSubmitTransactionRequest,
	) -> Result<(), CallError<latest::HostSubmitTransactionError>> {
		let transactions = self.connection.product_transactions()?;
		if self.accounts.current_session().is_none() {
			return Err(CallError::Domain(latest::HostSubmitTransactionError::PermissionDenied));
		}
		let product = &self.connection.product.product_id;
		transactions.register_signed(product, request).await.map_err(CallError::Domain)
	}

	/// One of the caller's groups.
	pub async fn read_group(
		&self,
		request: latest::HostDurableGroupRequest,
	) -> Result<latest::DurableGroup, CallError<latest::HostDurableGroupError>> {
		let transactions = self.connection.product_transactions()?;
		let product = &self.connection.product.product_id;
		let group_id = ProductTransactionGroupId::new(request.group);
		transactions.query_group(product, &group_id).await.map_err(CallError::Domain)
	}

	/// One of the caller's groups, and again after every change.
	pub fn follow_group(
		&self,
		request: latest::HostDurableGroupRequest,
	) -> Subscription<latest::DurableGroup, CallError<latest::HostDurableGroupError>> {
		let transactions = match self.connection.product_transactions() {
			Ok(transactions) => transactions,
			Err(error) => return Subscription::interrupted(error),
		};
		let product = self.connection.product.product_id.clone();
		let group_id = ProductTransactionGroupId::new(request.group);
		let groups = transactions.observe_group(product, group_id);
		Subscription::new(groups.map(|group| group.map_err(CallError::Domain)))
	}

	/// The caller's group ids.
	pub async fn list_product_groups(
		&self,
	) -> Result<Vec<String>, CallError<latest::HostDurableListError>> {
		let transactions = self.connection.product_transactions()?;
		let product = &self.connection.product.product_id;
		let group_ids = transactions.list_groups(product).await.map_err(CallError::Domain)?;
		let group_names: Vec<String> =
			group_ids.into_iter().map(ProductTransactionGroupId::into_string).collect();
		Ok(group_names)
	}

	async fn require_origin_access(
		&self,
		cx: &CallContext,
		origin: &latest::ProductAccountId,
	) -> Result<(), CallError<latest::HostCreateAndSubmitTransactionError>> {
		if self.may_use_product_account(&origin.dot_ns_identifier, cx).await {
			return Ok(());
		}
		Err(CallError::Domain(latest::HostCreateAndSubmitTransactionError::PermissionDenied))
	}
}

fn product_call_error(
	error: AuthorityError,
) -> CallError<latest::HostCreateAndSubmitTransactionError> {
	match error {
		AuthorityError::ConfirmationFailed(error) => CallError::HostFailure {
			reason: format!("product call confirmation failed: {error:?}"),
		},
		error => CallError::Domain(product_call_refusal(error)),
	}
}

fn product_call_refusal(error: AuthorityError) -> latest::HostCreateAndSubmitTransactionError {
	match error {
		AuthorityError::Rejected | AuthorityError::Disconnected => {
			latest::HostCreateAndSubmitTransactionError::Rejected
		},
		AuthorityError::ChainUnavailable { reason } => {
			latest::HostCreateAndSubmitTransactionError::ChainUnavailable { reason }
		},
		AuthorityError::ConfirmationFailed(error) => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason: format!("{error:?}") }
		},
		AuthorityError::Cancelled(error) => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason: error.to_string() }
		},
		AuthorityError::NotSupported { reason } |
		AuthorityError::Unavailable { reason } |
		AuthorityError::Unknown { reason } => {
			latest::HostCreateAndSubmitTransactionError::Unknown { reason }
		},
	}
}
