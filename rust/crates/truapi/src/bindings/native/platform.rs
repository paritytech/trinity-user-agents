use std::sync::Arc;

use super::{
	super::platform::CallbackPlatform,
	callbacks::{
		NativeBalanceCallbacks, NativeFundingCallbacks, NativePaymentCallbacks,
		NativeTopUpCallbacks,
	},
	engine_follow::{BalanceFollower, StatusFollower},
	funding_feed::{FundingChangeKind, write_resume_marker},
};
use crate::{
	Spawner,
	encrypted_storage::EncryptedStorage,
	installation::{InstallationId, InstallationIdProvider},
	latest,
	platform::{ProductContext, ProductId},
};
use futures::{
	FutureExt,
	stream::{self, BoxStream, StreamExt},
};
use zeroize::Zeroizing;

impl crate::durable::DurableWorkObserver for CallbackPlatform {
	fn durable_work_changed(&self, pending: bool) {
		self.callbacks.durable_work_changed(pending);
	}
}

#[async_trait::async_trait]
impl EncryptedStorage for CallbackPlatform {
	async fn read_encrypted(
		&self,
		key: &[u8],
	) -> Result<Option<Zeroizing<Vec<u8>>>, latest::GenericError> {
		let value = self.callbacks.encrypted_storage_read(key.to_vec()).await?;
		Ok(value.map(Zeroizing::new))
	}

	async fn write_encrypted(&self, key: &[u8], value: &[u8]) -> Result<(), latest::GenericError> {
		Ok(self.callbacks.encrypted_storage_write(key.to_vec(), value.to_vec()).await?)
	}

	async fn delete_encrypted(&self, key: &[u8]) -> Result<(), latest::GenericError> {
		Ok(self.callbacks.encrypted_storage_delete(key.to_vec()).await?)
	}
}

#[async_trait::async_trait]
impl InstallationIdProvider for CallbackPlatform {
	async fn current_installation(&self) -> Result<InstallationId, latest::GenericError> {
		let id = self.callbacks.current_installation().await?;
		InstallationId::try_from(id)
	}
}

/// [`crate::platform::FundingPlatform`] served by host-provided
/// [`NativeFundingCallbacks`].
pub struct FundingCallbackPlatform {
	/// Host funding overlay.
	pub funding: Arc<dyn NativeFundingCallbacks>,
	/// The core database directory, which holds the resume marker.
	pub database_directory: std::path::PathBuf,
}

#[async_trait::async_trait]
impl crate::platform::FundingPlatform for FundingCallbackPlatform {
	async fn present_funding(
		&self,
		product: Option<&ProductContext>,
		session: crate::platform::FundingPresentation,
	) -> Result<crate::platform::FundingPresentOutcome, latest::GenericError> {
		self.funding
			.present_funding(
				product.map(|product| product.product_id.clone()),
				session.intent,
				session.direction,
				session.amount,
			)
			.await
			.map_err(latest::GenericError::from)
	}

	async fn present_provider_frame(
		&self,
		provider: &ProductContext,
		intent: String,
		target: latest::FundingFrameTarget,
	) -> Result<latest::FundingFrameOutcome, latest::GenericError> {
		self.funding
			.present_provider_frame(provider.product_id.clone(), intent, target)
			.await
			.map_err(latest::GenericError::from)
	}

	fn close_provider_frame(&self, provider: &ProductContext, intent: String) {
		self.funding.close_provider_frame(provider.product_id.clone(), intent);
	}

	fn provider_frame_requested(&self, provider: &ProductContext, intent: String) {
		self.funding.provider_frame_requested(provider.product_id.clone(), intent);
	}

	async fn detected_country(&self) -> Option<String> {
		self.funding.detected_country().await
	}

	fn funding_quotes_changed(
		&self,
		intent: String,
		_quotes: Option<crate::platform::FundingQuoteList>,
	) {
		self.funding.funding_changed(Some(intent), FundingChangeKind::Quotes);
	}
}

impl crate::runtime::FundingFeed for FundingCallbackPlatform {
	fn funding_session_changed(&self, intent: String) {
		self.funding.funding_changed(Some(intent), FundingChangeKind::Session);
	}

	fn funding_in_progress_changed(&self, in_progress: bool) {
		write_resume_marker(&self.database_directory, in_progress);
	}

	fn funding_options_changed(&self, intent: String) {
		self.funding.funding_changed(Some(intent), FundingChangeKind::Options);
	}

	fn funding_providers_changed(&self) {
		self.funding.funding_changed(None, FundingChangeKind::Providers);
	}
}

/// What a product is told when it names a purse: native hosts hold only the
/// main one.
const MAIN_PURSE_ONLY: &str = "only the main purse is supported";

/// [`crate::platform::TopUpPlatform`] served by host-provided
/// [`NativeTopUpCallbacks`], following each top-up through a
/// [`StatusFollower`] the host pushes to with [`Self::notify_status`].
pub struct TopUpCallbackPlatform {
	top_up: Arc<dyn NativeTopUpCallbacks>,
	statuses: StatusFollower<latest::HostPaymentTopUpStatusSubscribeItem>,
}

impl TopUpCallbackPlatform {
	/// Serve top-ups from `top_up`, following them on `spawner`.
	pub fn new(top_up: Arc<dyn NativeTopUpCallbacks>, spawner: Spawner) -> Self {
		let host = top_up.clone();
		let follow = Arc::new(move |product_id, id| {
			let host = host.clone();
			async move { host.follow_top_up(product_id, id).await }.boxed()
		});
		Self { top_up, statuses: StatusFollower::new(follow, spawner) }
	}

	/// Take a status the host's engine reported for `product_id`'s top-up
	/// `id`.
	pub fn notify_status(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
		status: latest::HostPaymentTopUpStatusSubscribeItem,
	) {
		self.statuses.notify(product_id, id, status);
	}
}

#[async_trait::async_trait]
impl crate::platform::TopUpPlatform for TopUpCallbackPlatform {
	async fn top_up(
		&self,
		product: &ProductContext,
		request: crate::latest::HostPaymentTopUpRequest,
	) -> Result<(), crate::latest::HostPaymentTopUpError> {
		if request.into.is_some() {
			return Err(crate::latest::HostPaymentTopUpError::Unknown {
				reason: MAIN_PURSE_ONLY.into(),
			});
		}
		let id = request.id;
		self.top_up.top_up(product.product_id.clone(), request).await?;
		self.statuses.follow(product.product_id.clone(), id);
		Ok(())
	}

	fn subscribe_top_up_status(
		&self,
		product: &ProductContext,
		id: crate::Bytes32,
	) -> BoxStream<
		'static,
		Result<
			latest::HostPaymentTopUpStatusSubscribeItem,
			latest::HostPaymentTopUpStatusSubscribeError,
		>,
	> {
		self.statuses.subscribe(product.product_id.clone(), id)
	}
}

/// [`crate::platform::PaymentPlatform`] served by host-provided
/// [`NativePaymentCallbacks`], following each payment through a
/// [`StatusFollower`] the host pushes to with [`Self::notify_status`].
pub struct PaymentCallbackPlatform {
	payments: Arc<dyn NativePaymentCallbacks>,
	statuses: StatusFollower<latest::HostPaymentStatusSubscribeItem>,
}

impl PaymentCallbackPlatform {
	/// Serve payments from `payments`, following them on `spawner`.
	pub fn new(payments: Arc<dyn NativePaymentCallbacks>, spawner: Spawner) -> Self {
		let host = payments.clone();
		let follow = Arc::new(move |product_id, id| {
			let host = host.clone();
			async move { host.follow_payment(product_id, id).await }.boxed()
		});
		Self { payments, statuses: StatusFollower::new(follow, spawner) }
	}

	/// Take a status the host's engine reported for `product_id`'s payment
	/// `id`.
	pub fn notify_status(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
		status: latest::HostPaymentStatusSubscribeItem,
	) {
		self.statuses.notify(product_id, id, status);
	}
}

#[async_trait::async_trait]
impl crate::platform::PaymentPlatform for PaymentCallbackPlatform {
	async fn request_payment(
		&self,
		product: &ProductContext,
		request: crate::latest::HostPaymentRequest,
	) -> Result<(), crate::latest::HostPaymentError> {
		if request.from.is_some() {
			return Err(crate::latest::HostPaymentError::Unknown {
				reason: MAIN_PURSE_ONLY.into(),
			});
		}
		let id = request.id;
		self.payments.request_payment(product.product_id.clone(), request).await?;
		self.statuses.follow(product.product_id.clone(), id);
		Ok(())
	}

	fn subscribe_payment_status(
		&self,
		product: &ProductContext,
		id: crate::Bytes32,
	) -> BoxStream<
		'static,
		Result<latest::HostPaymentStatusSubscribeItem, latest::HostPaymentStatusSubscribeError>,
	> {
		self.statuses.subscribe(product.product_id.clone(), id)
	}
}

/// [`crate::platform::BalancePlatform`] served by host-provided
/// [`NativeBalanceCallbacks`], following the balance through a
/// [`BalanceFollower`] the host pushes to with [`Self::notify_balance`].
pub struct BalanceCallbackPlatform {
	follower: BalanceFollower,
}

impl BalanceCallbackPlatform {
	/// Serve balances from `balance`, following it on `spawner`.
	pub fn new(balance: Arc<dyn NativeBalanceCallbacks>, spawner: Spawner) -> Self {
		let follow = Arc::new(move || {
			let balance = balance.clone();
			async move { balance.follow_balance().await }.boxed()
		});
		Self { follower: BalanceFollower::new(follow, spawner) }
	}

	/// Take the balance the host's engine reported. The core drops it for a
	/// product whose balance access was revoked.
	pub fn notify_balance(&self, available: u128) {
		self.follower.notify(available);
	}
}

impl crate::platform::BalancePlatform for BalanceCallbackPlatform {
	fn subscribe_balance(
		&self,
		_product: &ProductContext,
		purse: Option<u32>,
	) -> BoxStream<
		'static,
		Result<latest::HostPaymentBalanceSubscribeItem, latest::HostPaymentBalanceSubscribeError>,
	> {
		if purse.is_some() {
			let error = latest::HostPaymentBalanceSubscribeError::Unknown {
				reason: MAIN_PURSE_ONLY.into(),
			};
			return stream::iter([Err(error)]).boxed();
		}
		self.follower
			.subscribe()
			.map(|balance| {
				balance.map(|available| latest::HostPaymentBalanceSubscribeItem { available })
			})
			.boxed()
	}
}
