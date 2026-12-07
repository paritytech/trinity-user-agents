//! Product-facing payment capability adapters.
//!
//! Payment returns typed domain errors; CoinPayment returns Unsupported.

use tracing::instrument;
use truapi::{
	CallContext, CallError, Subscription,
	api::{CoinPayment, Payment},
	latest,
	versioned::{
		FromLatest, IntoLatest, Versioned,
		coin_payment::{
    HostCoinPaymentCreateChequeError, HostCoinPaymentCreateChequeRequest,
    HostCoinPaymentCreateChequeResponse, HostCoinPaymentCreatePurseError,
    HostCoinPaymentCreatePurseRequest, HostCoinPaymentCreatePurseResponse,
    HostCoinPaymentCreateReceivableError, HostCoinPaymentCreateReceivableRequest,
    HostCoinPaymentCreateReceivableResponse, HostCoinPaymentDeletePurseError,
			HostCoinPaymentDeletePurseItem, HostCoinPaymentDeletePurseRequest,
			HostCoinPaymentDepositError, HostCoinPaymentDepositItem, HostCoinPaymentDepositRequest,
			HostCoinPaymentListenForError, HostCoinPaymentListenForItem,
			HostCoinPaymentListenForRequest, HostCoinPaymentQueryPurseError,
    HostCoinPaymentQueryPurseRequest, HostCoinPaymentQueryPurseResponse,
    HostCoinPaymentRebalancePurseError, HostCoinPaymentRebalancePurseItem,
			HostCoinPaymentRebalancePurseRequest, HostCoinPaymentRefundError,
			HostCoinPaymentRefundItem, HostCoinPaymentRefundRequest,
		},
		payment::{
    HostPaymentBalanceSubscribeError, HostPaymentBalanceSubscribeItem,
			HostPaymentBalanceSubscribeRequest, HostPaymentError, HostPaymentRequest,
			HostPaymentResponse, HostPaymentStatusSubscribeError, HostPaymentStatusSubscribeItem,
    HostPaymentStatusSubscribeRequest, HostPaymentTopUpError, HostPaymentTopUpRequest,
    HostPaymentTopUpResponse, HostPaymentTopUpStatusSubscribeError,
			HostPaymentTopUpStatusSubscribeItem, HostPaymentTopUpStatusSubscribeRequest,
		},
	},
};

use super::from_latest_error;
use core::time::Duration;

use futures::StreamExt;
use truapi::{v01, v02};

use crate::host_internal::sso_messages::{PaymentTopUpPayload, PaymentTopUpRequest};
use crate::runtime::native_chat::coin_sources_are_valid;
use crate::runtime::top_ups::TopUpUpdate;
use crate::runtime::authority::{AuthorityError, PaymentTopUpAuthorityError};
use crate::runtime::{
    PAYMENTS_NOT_IMPLEMENTED, ProductRuntimeHost, remote_authority_call, remote_authority_context,
    remote_authority_context_with_default,
};
use crate::platform::normalize_product_identifier;

#[truapi::async_trait]
impl CoinPayment for ProductRuntimeHost {
    #[instrument(skip_all, fields(runtime.method = "coin_payment.create_purse"))]
    async fn create_purse(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentCreatePurseRequest,
	) -> Result<HostCoinPaymentCreatePurseResponse, CallError<HostCoinPaymentCreatePurseError>> {
		let version = request.version();
		let _request = request.into_latest();
		Err(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.query_purse"))]
    async fn query_purse(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentQueryPurseRequest,
    ) -> Result<HostCoinPaymentQueryPurseResponse, CallError<HostCoinPaymentQueryPurseError>> {
		let version = request.version();
		let _request = request.into_latest();
		Err(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.rebalance_purse"))]
    async fn rebalance_purse(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentRebalancePurseRequest,
    ) -> Subscription<
        HostCoinPaymentRebalancePurseItem,
        CallError<HostCoinPaymentRebalancePurseError>,
    > {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.delete_purse"))]
    async fn delete_purse(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentDeletePurseRequest,
	) -> Subscription<HostCoinPaymentDeletePurseItem, CallError<HostCoinPaymentDeletePurseError>> {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.create_receivable"))]
    async fn create_receivable(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentCreateReceivableRequest,
    ) -> Result<
        HostCoinPaymentCreateReceivableResponse,
        CallError<HostCoinPaymentCreateReceivableError>,
    > {
		let version = request.version();
		let _request = request.into_latest();
		Err(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.create_cheque"))]
    async fn create_cheque(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentCreateChequeRequest,
	) -> Result<HostCoinPaymentCreateChequeResponse, CallError<HostCoinPaymentCreateChequeError>> {
		let version = request.version();
		let _request = request.into_latest();
		Err(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.deposit"))]
    async fn deposit(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentDepositRequest,
    ) -> Subscription<HostCoinPaymentDepositItem, CallError<HostCoinPaymentDepositError>> {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.refund"))]
    async fn refund(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentRefundRequest,
    ) -> Subscription<HostCoinPaymentRefundItem, CallError<HostCoinPaymentRefundError>> {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(from_latest_error(CallError::Unsupported, version))
    }

    #[instrument(skip_all, fields(runtime.method = "coin_payment.listen_for_payment"))]
    async fn listen_for_payment(
        &self,
        _cx: &CallContext,
		request: HostCoinPaymentListenForRequest,
    ) -> Subscription<HostCoinPaymentListenForItem, CallError<HostCoinPaymentListenForError>> {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(from_latest_error(CallError::Unsupported, version))
    }
}

#[truapi::async_trait]
impl Payment for ProductRuntimeHost {
    #[instrument(skip_all, fields(runtime.method = "payment.balance_subscribe"))]
    async fn balance_subscribe(
        &self,
        _cx: &CallContext,
		request: HostPaymentBalanceSubscribeRequest,
    ) -> Subscription<HostPaymentBalanceSubscribeItem, CallError<HostPaymentBalanceSubscribeError>>
    {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(CallError::Domain(HostPaymentBalanceSubscribeError::from_latest(
			latest::HostPaymentBalanceSubscribeError::PermissionDenied,
			version,
        )))
    }

    #[instrument(skip_all, fields(runtime.method = "payment.request"))]
    async fn request(
        &self,
        _cx: &CallContext,
		request: HostPaymentRequest,
    ) -> Result<HostPaymentResponse, CallError<HostPaymentError>> {
		let version = request.version();
		let _request = request.into_latest();
		Err(CallError::Domain(HostPaymentError::from_latest(
			latest::HostPaymentError::Unknown { reason: PAYMENTS_NOT_IMPLEMENTED.to_string() },
			version,
        )))
    }

    #[instrument(skip_all, fields(runtime.method = "payment.status_subscribe"))]
    async fn status_subscribe(
        &self,
        _cx: &CallContext,
		request: HostPaymentStatusSubscribeRequest,
	) -> Subscription<HostPaymentStatusSubscribeItem, CallError<HostPaymentStatusSubscribeError>> {
		let version = request.version();
		let _request = request.into_latest();
		Subscription::interrupted(CallError::Domain(HostPaymentStatusSubscribeError::from_latest(
			latest::HostPaymentStatusSubscribeError::Unknown {
                reason: PAYMENTS_NOT_IMPLEMENTED.to_string(),
            },
			version,
        )))
    }

    #[instrument(skip_all, fields(runtime.method = "payment.top_up"))]
    async fn top_up(
        &self,
        cx: &CallContext,
        request: HostPaymentTopUpRequest,
    ) -> Result<HostPaymentTopUpResponse, CallError<HostPaymentTopUpError>> {
        match request {
            HostPaymentTopUpRequest::V1(request) => self
                .claim_top_up(cx, request)
                .await
                .map(|()| HostPaymentTopUpResponse::V1)
                .map_err(|error| error.map_domain(HostPaymentTopUpError::V1)),
            HostPaymentTopUpRequest::V2(request) => self
                .start_top_up(request)
                .map(|()| HostPaymentTopUpResponse::V2)
                .map_err(|error| error.map_domain(HostPaymentTopUpError::V2)),
        }
    }

    #[instrument(skip_all, fields(runtime.method = "payment.top_up_status_subscribe"))]
    async fn top_up_status_subscribe(
        &self,
        _cx: &CallContext,
        request: HostPaymentTopUpStatusSubscribeRequest,
    ) -> Subscription<
        HostPaymentTopUpStatusSubscribeItem,
        CallError<HostPaymentTopUpStatusSubscribeError>,
    > {
        let HostPaymentTopUpStatusSubscribeRequest::V1(v01::HostPaymentTopUpStatusSubscribeRequest {
            id,
        }) = request;
        let followed = normalize_product_identifier(&self.product_id())
            .ok()
            .and_then(|product| self.services.top_ups.follow(&product, id));
        let Some(updates) = followed else {
            return Subscription::interrupted(CallError::Domain(
                HostPaymentTopUpStatusSubscribeError::V1(
                    v01::HostPaymentTopUpStatusSubscribeError::TopUpNotFound,
                ),
            ));
        };
        Subscription::new(updates.map(|update| match update {
            TopUpUpdate::Status(status) => Ok(HostPaymentTopUpStatusSubscribeItem::V1(status)),
            TopUpUpdate::Failed(reason) => Err(CallError::Domain(
                HostPaymentTopUpStatusSubscribeError::V1(
                    v01::HostPaymentTopUpStatusSubscribeError::Unknown { reason },
                ),
            )),
        }))
    }
}

/// How long a background top-up claim may take: the wallet waits for the
/// coins to reach a finalized block, then for its own claim to.
const TOP_UP_CLAIM_TIMEOUT: Duration = Duration::from_secs(10 * 60);

impl ProductRuntimeHost {
    /// A v0.1 top-up: claim the coins now, and answer with the outcome.
    async fn claim_top_up(
        &self,
        cx: &CallContext,
        request: v01::HostPaymentTopUpRequest,
    ) -> Result<(), CallError<v01::HostPaymentTopUpError>> {
        // Install the secret guard before any rejection or suspension point.
        let mut request = PaymentTopUpRequest {
            calling_product_id: self.product_id(),
            payload: PaymentTopUpPayload::V1(request),
        };
        request.calling_product_id = normalize_product_identifier(&request.calling_product_id)
            .map_err(|_| CallError::Domain(v01::HostPaymentTopUpError::InvalidSource))?;
        let session = self
            .authority
            .current_session()
            .ok_or_else(|| payment_top_up_error(AuthorityError::Disconnected.into()))?;
        let cx = remote_authority_context(cx);
        remote_authority_call(&cx, self.authority.payment_top_up(&cx, &session, request))
            .await
            .map_err(payment_top_up_error)
    }

    /// A v0.2 top-up: accept it under its id, then claim in the background
    /// and publish the outcome to the id's followers.
    fn start_top_up(
        &self,
        request: v02::HostPaymentTopUpRequest,
    ) -> Result<(), CallError<v02::HostPaymentTopUpError>> {
        let v02::HostPaymentTopUpRequest { into, amount, source, id, funding } = request;
        // Install the secret guard before any rejection.
        let mut request = PaymentTopUpRequest {
            calling_product_id: self.product_id(),
            payload: PaymentTopUpPayload::V1(v01::HostPaymentTopUpRequest { into, amount, source }),
        };
        let PaymentTopUpPayload::V1(payload) = &request.payload;
        if funding.is_some() {
            return Err(CallError::Domain(v02::HostPaymentTopUpError::FundingNotServed));
        }
        if amount == 0 {
            return Err(CallError::Domain(v02::HostPaymentTopUpError::InvalidAmount));
        }
        if !matches!(&payload.source, v01::PaymentTopUpSource::Coins { sr25519_secret_keys } if coin_sources_are_valid(sr25519_secret_keys))
        {
            return Err(CallError::Domain(v02::HostPaymentTopUpError::InvalidSource));
        }
        let product = normalize_product_identifier(&request.calling_product_id)
            .map_err(|_| CallError::Domain(v02::HostPaymentTopUpError::InvalidSource))?;
        request.calling_product_id = product.clone();
        let session = self.authority.current_session().ok_or_else(|| {
            CallError::Domain(v02::HostPaymentTopUpError::Unknown {
                reason: "Wallet session is not active".to_string(),
            })
        })?;
        if !self.services.top_ups.begin(&product, id) {
            return Err(CallError::Domain(v02::HostPaymentTopUpError::AlreadyExists));
        }
        let authority = self.authority.clone();
        let services = self.services.clone();
        (self.services.spawner)(Box::pin(async move {
            let cx = remote_authority_context_with_default(&CallContext::default(), TOP_UP_CLAIM_TIMEOUT);
            let result =
                remote_authority_call(&cx, authority.payment_top_up(&cx, &session, request)).await;
            services.top_ups.update(&product, id, top_up_outcome(result));
        }));
        Ok(())
    }
}

/// What a finished claim tells the top-up's followers.
fn top_up_outcome(result: Result<(), PaymentTopUpAuthorityError>) -> TopUpUpdate {
    match result {
        Ok(()) => TopUpUpdate::Status(v01::HostPaymentTopUpStatusSubscribeItem::Claimed {
            finalized: true,
        }),
        Err(PaymentTopUpAuthorityError::Domain(v01::HostPaymentTopUpError::PartialPayment {
            credited,
        })) => TopUpUpdate::Status(v01::HostPaymentTopUpStatusSubscribeItem::ClaimedPartially {
            actual_claimed: credited,
        }),
        Err(PaymentTopUpAuthorityError::Domain(v01::HostPaymentTopUpError::InsufficientFunds)) => {
            TopUpUpdate::Status(v01::HostPaymentTopUpStatusSubscribeItem::NotClaimed)
        },
        Err(error) => TopUpUpdate::Failed(match v01::HostPaymentTopUpError::from(error) {
            v01::HostPaymentTopUpError::Unknown { reason } => reason,
            other => format!("{other:?}"),
        }),
    }
}

fn payment_top_up_error(error: PaymentTopUpAuthorityError) -> CallError<v01::HostPaymentTopUpError> {
    CallError::Domain(error.into())
}
