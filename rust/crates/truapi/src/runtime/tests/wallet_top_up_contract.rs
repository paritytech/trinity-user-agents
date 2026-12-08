use super::*;
use crate::platform::{
	CoinageWalletHost, HostInfo, NativeCoinageOperation, NativeCoinageRequest,
	NativeCoinageResponse, NativeCoinageTopUpOutcome,
};
use futures::{FutureExt, StreamExt, channel::oneshot, executor::block_on};
use truapi::{
	api::Payment,
	versioned::payment::{
		HostPaymentTopUpError, HostPaymentTopUpRequest, HostPaymentTopUpStatusSubscribeError,
		HostPaymentTopUpStatusSubscribeItem, HostPaymentTopUpStatusSubscribeRequest,
	},
};

const ID: [u8; 32] = [7; 32];
const PRODUCT: &str = "checkout.dot";
type Status = v01::HostPaymentTopUpStatusSubscribeItem;
type WireStatus =
	Result<HostPaymentTopUpStatusSubscribeItem, CallError<HostPaymentTopUpStatusSubscribeError>>;

// Keep settlement unresolved until the product receives Claiming. The production
// signing runtime's wallet adapter owns the accepted id and status stream; only
// the trusted settlement backend is controlled by this fixture.
struct GatedCoinage(Mutex<Option<oneshot::Receiver<NativeCoinageTopUpOutcome>>>);

#[async_trait::async_trait]
impl CoinageWalletHost for GatedCoinage {
	async fn native_coinage(
		&self,
		request: NativeCoinageRequest,
	) -> Result<NativeCoinageResponse, v01::GenericError> {
		match &zeroize::Zeroizing::new(request).operation {
			NativeCoinageOperation::Reconcile => Ok(NativeCoinageResponse::Done),
			NativeCoinageOperation::TopUp { product_id, .. } => {
				assert_eq!(product_id, PRODUCT);
				let outcome = self.0.lock().unwrap().take().expect("only one accepted top-up");
				Ok(NativeCoinageResponse::TopUp { outcome: outcome.await.unwrap() })
			},
			_ => panic!("unexpected wallet operation"),
		}
	}
}

async fn wallet() -> (
	Arc<RuntimeServices>,
	Arc<SigningHost>,
	Arc<GatedCoinage>,
	oneshot::Sender<NativeCoinageTopUpOutcome>,
) {
	let (send, receive) = oneshot::channel();
	let custody = Arc::new(GatedCoinage(Mutex::new(Some(receive))));
	let services = RuntimeServices::with_wallet(
		stub_platform(),
		HostInfo {
			name: "Test host".into(),
			icon: None,
			version: None,
			platform: truapi::latest::HostPlatform::Web,
		},
		crate::test_support::test_stack(
			"dot",
			[0; 32],
			[0xbb; 32],
			crate::test_support::UNSERVED_GENESIS,
		),
		Spawner::for_test(),
		None,
		None,
		Some(custody.clone()),
		None,
	);
	let signing = SigningHost::new(services.clone());
	services.install_wallet_top_up(signing.accounts().holder());
	signing.activate_local_session(RootEntropy::new(ENTROPY)).await.unwrap();
	(services, signing, custody, send)
}

fn coin_key() -> [u8; 64] {
	schnorrkel::MiniSecretKey::from_bytes(&[0xa7; 32])
		.unwrap()
		.expand(schnorrkel::ExpansionMode::Ed25519)
		.to_bytes()
}

fn request(keys: Vec<[u8; 64]>) -> HostPaymentTopUpRequest {
	HostPaymentTopUpRequest::V2(truapi::latest::HostPaymentTopUpRequest {
		into: None,
		amount: 100,
		source: v01::PaymentTopUpSource::Coins { sr25519_secret_keys: keys },
		id: ID,
		funding: None,
	})
}

async fn follow(
	host: &impl Payment,
	id: [u8; 32],
) -> truapi::Subscription<
	HostPaymentTopUpStatusSubscribeItem,
	CallError<HostPaymentTopUpStatusSubscribeError>,
> {
	host.top_up_status_subscribe(
		&CallContext::default(),
		HostPaymentTopUpStatusSubscribeRequest::V1(v01::HostPaymentTopUpStatusSubscribeRequest {
			id,
		}),
	)
	.await
}

async fn with_deadline<T>(op: impl Future<Output = T>) -> T {
	let op = op.fuse();
	let deadline = futures_timer::Delay::new(std::time::Duration::from_secs(3)).fuse();
	futures::pin_mut!(op, deadline);
	futures::select! {
		result = op => result,
		_ = deadline => panic!("top-up status did not arrive"),
	}
}

#[test]
fn wallet_top_up_v02_accepts_before_settlement_and_streams_each_terminal_outcome() {
	block_on(async {
		use NativeCoinageTopUpOutcome as Outcome;
		for (outcome, expected) in [
			(Outcome::Cleared, Status::Claimed { finalized: true }),
			(
				Outcome::Partial { credited_amount_raw: "47".into() },
				Status::ClaimedPartially { actual_claimed: 47 },
			),
			(Outcome::NotClaimed, Status::NotClaimed),
		] {
			let (services, signing, _, settle) = wallet().await;
			let host = product_runtime_for(services.clone(), signing.clone(), PRODUCT);
			let cx = CallContext::default();
			host.top_up(&cx, request(vec![coin_key()]))
				.now_or_never()
				.expect("v0.2 accepts before settlement")
				.expect("valid coin source");
			let mut statuses = Box::pin(follow(&host, ID).await);
			assert_eq!(
				with_deadline(statuses.next()).await,
				Some(Ok(HostPaymentTopUpStatusSubscribeItem::V1(Status::Claiming)))
			);
			let other = product_runtime_for(services.clone(), signing.clone(), "another.dot");
			let got = with_deadline(follow(&other, ID).await.collect::<Vec<_>>()).await;
			assert_eq!(got, [not_found()]);
			assert!(settle.send(outcome).is_ok());
			let terminal = Ok(HostPaymentTopUpStatusSubscribeItem::V1(expected));
			assert_eq!(with_deadline(statuses.collect::<Vec<_>>()).await, [terminal.clone()]);
			let reopened = product_runtime_for(services, signing, PRODUCT);
			assert_eq!(
				with_deadline(follow(&reopened, ID).await.collect::<Vec<_>>()).await,
				[terminal]
			);
		}
	});
}

#[test]
fn wallet_top_up_v02_rejects_malformed_or_duplicate_secrets_before_accepting() {
	block_on(async {
		let (services, signing, custody, _settle) = wallet().await;
		let host = product_runtime_for(services, signing, PRODUCT);
		let cx = CallContext::default();
		for keys in [vec![[0xff; 64]], vec![coin_key(), coin_key()]] {
			assert!(matches!(
				host.top_up(&cx, request(keys)).now_or_never(),
				Some(Err(CallError::Domain(HostPaymentTopUpError::V2(
					truapi::latest::HostPaymentTopUpError::InvalidSource
				))))
			));
			assert_eq!(
				with_deadline(follow(&host, ID).await.collect::<Vec<_>>()).await,
				[not_found()]
			);
		}
		assert!(custody.0.lock().unwrap().is_some(), "invalid coins never reach custody");
	});
}

#[test]
fn wallet_top_up_status_reports_an_unknown_id() {
	block_on(async {
		let (services, signing, _, _settle) = wallet().await;
		let host = product_runtime_for(services, signing, PRODUCT);
		assert_eq!(with_deadline(follow(&host, ID).await.collect::<Vec<_>>()).await, [not_found()]);
	});
}

fn not_found() -> WireStatus {
	Err(CallError::Domain(HostPaymentTopUpStatusSubscribeError::V1(
		v01::HostPaymentTopUpStatusSubscribeError::TopUpNotFound,
	)))
}
