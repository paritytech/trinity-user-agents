//! The `Signing` calls over a product's durable transactions in the browser,
//! where no durable engine runs, so each one answers `Unsupported`.

use truapi::{CallContext, CallError, Subscription, latest};

use crate::runtime::{AccountHolder, ProductRuntimeHost};

impl<H: AccountHolder> ProductRuntimeHost<H> {
	/// Answers `Unsupported`.
	pub async fn confirm_and_register_call(
		&self,
		_cx: &CallContext,
		_request: latest::HostCreateAndSubmitTransactionRequest,
	) -> Result<(), CallError<latest::HostCreateAndSubmitTransactionError>> {
		Err(CallError::Unsupported)
	}

	/// Answers `Unsupported`.
	pub async fn register_signed_transaction(
		&self,
		_request: latest::HostSubmitTransactionRequest,
	) -> Result<(), CallError<latest::HostSubmitTransactionError>> {
		Err(CallError::Unsupported)
	}

	/// Answers `Unsupported`.
	pub async fn read_group(
		&self,
		_request: latest::HostDurableGroupRequest,
	) -> Result<latest::DurableGroup, CallError<latest::HostDurableGroupError>> {
		Err(CallError::Unsupported)
	}

	/// Ends at once with `Unsupported`.
	pub fn follow_group(
		&self,
		_request: latest::HostDurableGroupRequest,
	) -> Subscription<latest::DurableGroup, CallError<latest::HostDurableGroupError>> {
		Subscription::interrupted(CallError::Unsupported)
	}

	/// Answers `Unsupported`.
	pub async fn list_product_groups(
		&self,
	) -> Result<Vec<String>, CallError<latest::HostDurableListError>> {
		Err(CallError::Unsupported)
	}
}
