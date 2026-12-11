use super::super::HostRejection;
use crate::{ProductId, latest};

/// Native payment engine, which pays from the user's balance to an account.
/// The core follows payments through [`Self::follow_payment`]; the host
/// pushes engine status through [`crate::bindings::PaymentFeed`].
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativePaymentCallbacks: Send + Sync {
	/// Ask the user to approve payment `request` for `product_id`, returning
	/// once the user has decided: `Ok` when they authorized it and the host
	/// took it on. Its id is unique across products. Its amount is a decimal
	/// string of CASH units.
	async fn request_payment(
		&self,
		product_id: ProductId,
		request: latest::HostPaymentRequest,
	) -> Result<(), latest::HostPaymentError>;

	/// Follow `product_id`'s payment `id` on the engine, pushing each status
	/// it reports through `notify_payment_status`, and return when the
	/// engine's stream ends. `PaymentNotFound` when the engine holds no such
	/// payment. The core drops the call once it has a final status.
	async fn follow_payment(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
	) -> Result<(), latest::HostPaymentStatusSubscribeError>;
}

/// Native top-up engine, which claims a source's funds into the user's
/// balance. The core follows top-ups through [`Self::follow_top_up`]; the host
/// pushes engine status through [`crate::bindings::TopUpFeed`].
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeTopUpCallbacks: Send + Sync {
	/// Start top-up `request` for `product_id`, returning once the host has
	/// accepted it. Its amount is a decimal string of CASH units.
	async fn top_up(
		&self,
		product_id: ProductId,
		request: latest::HostPaymentTopUpRequest,
	) -> Result<(), latest::HostPaymentTopUpError>;

	/// Follow `product_id`'s top-up `id` on the engine, pushing each status
	/// it reports through `notify_top_up_status`, and return when the
	/// engine's stream ends. `TopUpNotFound` when the engine holds no such
	/// top-up. The core drops the call once it has a final status.
	async fn follow_top_up(
		&self,
		product_id: ProductId,
		id: crate::Bytes32,
	) -> Result<(), latest::HostPaymentTopUpStatusSubscribeError>;
}

/// Native balance view, which shares the user's spendable balance with a
/// product. The core follows the balance through [`Self::follow_balance`]; the
/// host pushes each balance through [`crate::bindings::BalanceFeed`].
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeBalanceCallbacks: Send + Sync {
	/// Follow the user's spendable balance, pushing the current one and each
	/// change through `notify_balance`, and return when the stream ends. The
	/// core drops the call once no product follows the balance, and calls
	/// again when one does.
	async fn follow_balance(&self) -> Result<(), HostRejection>;
}

/// Native funding overlay. A host with a funding modality passes an
/// implementation to `HostStorage::set_funding_callbacks`;
/// without one, funding requests answer `Unsupported`.
#[uniffi::export(rust, foreign)]
#[async_trait::async_trait]
pub trait NativeFundingCallbacks: Send + Sync {
	/// Show the funding overlay for session `intent`, which `product_id`
	/// opened, or the host itself when `None`, on the screen `direction`
	/// names, and report whether the user started or dismissed it. `amount`
	/// is a decimal string of CASH units. A `cancel_funding` while the
	/// overlay is up drops this call, which cancels the Swift `Task` or the
	/// Kotlin coroutine running it: take the overlay down on cancellation
	/// (`withTaskCancellationHandler`, `invokeOnCancellation`).
	async fn present_funding(
		&self,
		product_id: Option<ProductId>,
		intent: String,
		direction: latest::FundingDirection,
		amount: Option<u128>,
	) -> Result<crate::platform::FundingPresentOutcome, HostRejection>;

	/// Provider `provider_id` asked to show a screen for session `intent`.
	/// The core holds it until the host calls `open_provider_frame(intent)`:
	/// at once while the user looks at the session, otherwise once the user
	/// taps a notice that the provider wants to show something.
	fn provider_frame_requested(&self, provider_id: ProductId, intent: String);

	/// Show `target` for provider `provider_id`'s session `intent` in a frame
	/// the host owns, and report how it closed. Called only once the host
	/// opened the request `provider_frame_requested` announced. A page is a
	/// checked https URL: answer `Returned` when it reaches its return URL.
	/// The core closes the frame through `close_provider_frame` once the
	/// session's payment moved.
	async fn present_provider_frame(
		&self,
		provider_id: ProductId,
		intent: String,
		target: latest::FundingFrameTarget,
	) -> Result<latest::FundingFrameOutcome, HostRejection>;

	/// Close the frame `present_provider_frame` shows for provider
	/// `provider_id`'s session `intent`, answering that call `Closed`. Does
	/// nothing when no frame is open for it.
	fn close_provider_frame(&self, provider_id: ProductId, intent: String);

	/// The country the user is likely in, as an ISO 3166-1 alpha-2 code:
	/// the device's coarse location when already permitted, then its SIM or
	/// network country, then its locale's region. Never asks for a
	/// permission. `None` when nothing says.
	async fn detected_country(&self) -> Option<String>;

	/// Funding state the host reads back from the runtime changed: `kind`
	/// says what, `intent` which session, `None` for `Providers`. The core has updated what the
	/// runtime answers before it calls.
	fn funding_changed(&self, intent: Option<String>, kind: super::funding_feed::FundingChangeKind);
}
