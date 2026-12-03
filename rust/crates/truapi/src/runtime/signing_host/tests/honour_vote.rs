use super::*;

use futures::{FutureExt, StreamExt};
use parity_scale_codec::Encode;
use truapi::{
	api::Honour,
	latest::{HonourAction, HonourDirection},
	versioned::honour::{
		HostHonourClearRequest, HostHonourStatusSubscribeItem, HostHonourStatusSubscribeRequest,
		HostHonourVoteError, HostHonourVoteRequest,
	},
};

use crate::platform::{HonourNotice, HonourSheet};

/// People metadata from before the runtime gained the `Honour` pallet.
const PEOPLE_METADATA_WITHOUT_HONOUR: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata.scale");

/// People metadata with the `Honour` pallet from before individuality-community
/// PR 257.
const PEOPLE_METADATA: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata-v16.scale");

/// A real `Members.Collections` value from the live People chain.
const LIVE_COLLECTION: &str = r#""0x000001043e000900""#;

fn vote_request() -> HostHonourVoteRequest {
	HostHonourVoteRequest::V1(v01::HostHonourVoteRequest {
		subject: v01::HonourSubject::Product(ProductId::for_test("chess.dot")),
		direction: v01::HonourDirection::Up,
	})
}

/// The answers a People chain client needs to open on `metadata`.
fn people_chain(metadata: &[u8]) -> Vec<(&'static str, String)> {
	vec![
		(
			"state_getRuntimeVersion",
			r#"{"specVersion":1000000,"transactionVersion":1}"#.to_string(),
		),
		("chain_getBlockHash", format!(r#""0x{}""#, hex::encode([0u8; 32]))),
		(
			"Metadata_metadata_at_version",
			format!(r#""0x{}""#, hex::encode(Some(metadata.to_vec()).encode())),
		),
	]
}

/// A People chain with `Honour` from before PR 257, whose only People ring
/// has no keys, so the signed-in user is not a full person.
fn people_chain_with_empty_ring() -> Vec<(&'static str, String)> {
	let mut answers = people_chain(PEOPLE_METADATA);
	answers.extend([
		("chain_getFinalizedHead", format!(r#""0x{}""#, hex::encode([1u8; 32]))),
		("state_getStorage", LIVE_COLLECTION.to_string()),
		// `CurrentRingIndex` is 0, and ring 0 has no keys and no status.
		("state_getStorage", r#""0x00000000""#.to_string()),
		("state_getStorage", "null".to_string()),
		("state_getStorage", "null".to_string()),
	]);
	answers
}

/// A product runtime with a signed-in user and a durable engine, which the
/// returned directory contains.
fn active_runtime(
	platform: Arc<StubPlatform>,
) -> (tempfile::TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let (services, authority) = signing_runtime_with_platform(platform);
	let (dir, db) = crate::store::open_temporary_core_db();
	let engine = crate::durable::engine_on(db, crate::durable::DurableRegistry::new());
	assert!(services.install_durable_engine(engine));
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	(dir, product_runtime(services, authority))
}

/// Fails the test when `call` does not finish in 30 seconds, which happens
/// when it waits on a chain read the stub does not answer.
fn run_with_timeout<T>(call: impl Future<Output = T>) -> T {
	futures::executor::block_on(async {
		futures::select! {
			result = call.fuse() => result,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("the call did not finish in 30 seconds")
			}
		}
	})
}

fn vote(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> Result<(), CallError<HostHonourVoteError>> {
	run_with_timeout(Honour::vote(runtime, &CallContext::default(), vote_request())).map(|_| ())
}

/// A product can tell a host that cannot vote from a vote that failed, and
/// the user sees no sheet for a vote the host cannot cast.
#[test]
fn people_chain_without_honour_unsupported() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain(PEOPLE_METADATA_WITHOUT_HONOUR),
		..Default::default()
	});
	// With an engine installed, only the missing pallet can answer `Unsupported`.
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	assert_eq!(voted, Err(CallError::Unsupported));
	assert!(platform.honour_reviews.lock().unwrap().is_empty());
}

/// A runtime without `clear` cannot withdraw a vote, so the user sees no
/// sheet for a clear.
#[test]
fn clear_without_clear_call_unsupported() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain(PEOPLE_METADATA),
		..Default::default()
	});
	let (_dir, runtime) = active_runtime(platform.clone());
	let request = HostHonourClearRequest::V1(v01::HostHonourClearRequest {
		subject: v01::HonourSubject::Product(ProductId::for_test("chess.dot")),
	});

	let cleared = run_with_timeout(Honour::clear(&runtime, &CallContext::default(), request));

	assert_eq!(cleared, Err(CallError::Unsupported));
	assert!(platform.honour_reviews.lock().unwrap().is_empty());
}

/// Without a signed-in session there is no key to vote with, so a vote fails
/// with `Denied`.
#[test]
fn vote_without_session_denial() {
	let (services, authority) = signing_runtime_with_platform(Arc::new(StubPlatform::default()));
	let runtime = product_runtime(services, authority);

	assert_eq!(vote(&runtime), Err(CallError::Denied));
}

/// A product learns that the user is not a full person only after the user
/// saw a sheet that states it, so calling `vote` does not probe personhood.
#[test]
fn not_eligible_after_notice_sheet() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain_with_empty_ring(),
		..Default::default()
	});
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	assert_eq!(
		voted,
		Err(CallError::Domain(HostHonourVoteError::V1(v01::HostHonourVoteError::NotEligible)))
	);
	let sheets = platform
		.honour_reviews
		.lock()
		.unwrap()
		.iter()
		.map(|review| (review.action, review.sheet.clone()))
		.collect::<Vec<_>>();
	assert_eq!(
		sheets,
		[(
			HonourAction::Vote(HonourDirection::Up),
			HonourSheet::Notice { reason: HonourNotice::NotEligible },
		)]
	);
}

/// A host that declines without showing the notice must not hand the product
/// the reason, or a product could probe personhood through such a host.
#[test]
fn notice_decline_without_reason() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain_with_empty_ring(),
		honour_declined: true,
		..Default::default()
	});
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	assert_eq!(
		voted,
		Err(CallError::Domain(HostHonourVoteError::V1(v01::HostHonourVoteError::Declined)))
	);
}

/// A product subscribes after its own vote or clear, so with none on this
/// host the subscription reports `None` and ends instead of polling forever.
#[test]
fn status_subscription_end_after_none() {
	let (_dir, runtime) = active_runtime(Arc::new(StubPlatform::default()));
	let request = HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
		subject: v01::HonourSubject::Product(ProductId::for_test("chess.dot")),
	});

	let statuses = run_with_timeout(async {
		Honour::status_subscribe(&runtime, &CallContext::default(), request)
			.await
			.collect::<Vec<_>>()
			.await
	});

	assert_eq!(
		statuses,
		[Ok(HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::None))]
	);
}
