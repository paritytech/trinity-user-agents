//! Adapt wallet-owned coin import to the canonical payment start and status interface.

use futures::{FutureExt, StreamExt, channel::oneshot, future::{BoxFuture, Shared}, stream::{self, BoxStream}};
use std::{collections::HashMap, sync::{Arc, Mutex, Weak}};
use truapi::{Bytes32, CallContext, latest::{
	HostPaymentTopUpError as StartError, HostPaymentTopUpRequest, HostPaymentTopUpStatusSubscribeError as StatusError,
	HostPaymentTopUpStatusSubscribeItem as Status, PaymentTopUpSource,
}};
use zeroize::Zeroize;

use super::authority::{AccountCaller, AccountHolder, AccountInvocation, PaymentTopUpAuthorityError, WalletTopUpError};
use crate::{Spawner, platform::{ProductContext, TopUpPlatform}};

type Outcome = Result<Status, StatusError>;
type Claim = Shared<BoxFuture<'static, Outcome>>;
const MAX_CLAIMS: usize = 4096;

pub(super) struct WalletTopUps<H> {
	holder: Weak<H>,
	spawner: Spawner,
	// The core has already bound this id to the product. Also bind it to the
	// wallet so another wallet on the same host cannot see or collide with it.
	claims: Mutex<HashMap<([u8; 32], Bytes32), Claim>>,
}

impl<H> WalletTopUps<H> {
	pub(super) fn new(holder: &Arc<H>, spawner: Spawner) -> Arc<Self> {
		Arc::new(Self { holder: Arc::downgrade(holder), spawner, claims: Default::default() })
	}
}

struct Incoming(Option<HostPaymentTopUpRequest>);

impl Drop for Incoming {
	fn drop(&mut self) {
		if let Some(request) = &mut self.0 {
			match &mut request.source {
				PaymentTopUpSource::Coins { sr25519_secret_keys } => sr25519_secret_keys.zeroize(),
				PaymentTopUpSource::PrivateKey { sr25519_secret_key } => sr25519_secret_key.zeroize(),
				PaymentTopUpSource::ProductAccount { .. } => {},
			}
		}
	}
}

#[async_trait::async_trait]
impl<H: AccountHolder> TopUpPlatform for WalletTopUps<H> {
	async fn top_up(
		&self,
		product: &ProductContext,
		request: HostPaymentTopUpRequest,
	) -> Result<(), StartError> {
		let mut incoming = Incoming(Some(request));
		let request = incoming.0.as_ref().expect("request is owned until claimed");
		if request.funding.is_some() {
			return Err(StartError::FundingNotServed);
		}
		if request.into.is_some_and(|purse| purse != truapi::v01::MAIN_PURSE) {
			return Err(StartError::InvalidSource);
		}
		let PaymentTopUpSource::Coins { sr25519_secret_keys } = &request.source else {
			return Err(StartError::InvalidSource);
		};
		if sr25519_secret_keys.is_empty() || sr25519_secret_keys.len() > 4096 {
			return Err(StartError::InvalidSource);
		}
		let mut unique = std::collections::HashSet::with_capacity(sr25519_secret_keys.len());
		for bytes in sr25519_secret_keys {
			let secret = crate::host_internal::extrinsic::sr25519_secret_from_bytes(bytes)
				.map_err(|_| StartError::InvalidSource)?;
			if !unique.insert(secret.to_public().to_bytes()) {
				return Err(StartError::InvalidSource);
			}
		}
		let Some(holder) = self.holder.upgrade() else {
			return Err(inactive());
		};
		let session = holder.current_session().ok_or_else(inactive)?;
		let key = (session.public_key, request.id);
		let (send, receive) = oneshot::channel();
		let claim = receive.map(|outcome| outcome.unwrap_or_else(|_| Err(unresolved()))).boxed().shared();
		{
			let mut claims = self.claims.lock().expect("top-up registry poisoned");
			if claims.contains_key(&key) {
				return Err(StartError::AlreadyExists);
			}
			if claims.len() == MAX_CLAIMS {
				return Err(StartError::Unknown { reason: "Top-up history is full".into() });
			}
			claims.insert(key, claim);
		}
		let product = product.clone();
		self.spawner.spawn(async move {
			let call = CallContext::default();
			let invocation = AccountInvocation {
				call: &call, session: &session, caller: AccountCaller::Local { product: &product },
			};
			let request = incoming.0.take().expect("accepted top-up has a request");
			let outcome = match holder.payment_top_up(invocation, request).await {
				Ok(()) => Ok(Status::Claimed { finalized: true }),
				Err(PaymentTopUpAuthorityError::Domain(WalletTopUpError::PartialPayment { credited })) => {
					Ok(Status::ClaimedPartially { actual_claimed: credited })
				},
				Err(PaymentTopUpAuthorityError::Domain(WalletTopUpError::InsufficientFunds | WalletTopUpError::InvalidSource)) => {
					Ok(Status::NotClaimed)
				},
				Err(_) => Err(unresolved()),
			};
			let _ = send.send(outcome);
		});
		Ok(())
	}

	fn subscribe_top_up_status(&self, _product: &ProductContext, id: Bytes32) -> BoxStream<'static, Outcome> {
		let active = self.holder.upgrade().and_then(|holder| holder.current_session());
		let Some(session) = active else {
			return stream::iter([Err(StatusError::TopUpNotFound)]).boxed();
		};
		let pending = self.claims.lock().expect("top-up registry poisoned")
			.get(&(session.public_key, id)).cloned();
		let Some(claim) = pending else {
			return stream::iter([Err(StatusError::TopUpNotFound)]).boxed();
		};
		if let Some(outcome) = claim.clone().now_or_never() {
			return stream::iter([outcome]).boxed();
		}
		let holder = self.holder.clone();
		stream::iter([Ok(Status::Claiming)]).chain(stream::once(async move {
			let outcome = claim.await;
			if holder.upgrade().is_some_and(|holder| holder.require_current_session(&session).is_ok()) {
				outcome
			} else {
				Err(StatusError::TopUpNotFound)
			}
		})).boxed()
	}
}

fn inactive() -> StartError {
	StartError::Unknown { reason: "Wallet session is not active".into() }
}

fn unresolved() -> StatusError {
	StatusError::Unknown { reason: "Top-up settlement could not be determined".into() }
}
