use super::*;

use futures::{FutureExt, StreamExt};
use parity_scale_codec::Encode;
use truapi::{
	api::Honour,
	latest::{HonourAction, HonourDirection},
	versioned::honour::{
		HostHonourStatusSubscribeItem, HostHonourStatusSubscribeRequest, HostHonourVoteError,
		HostHonourVoteRequest,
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
		subject: v01::HonourSubject::Product("chess.dot".to_owned()),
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

fn vote(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> Result<(), CallError<HostHonourVoteError>> {
	let cx = CallContext::default();
	futures::executor::block_on(async {
		futures::select! {
			result = Honour::vote(runtime, &cx, vote_request()).fuse() => result,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("the vote blocked on a chain read the stub does not answer")
			}
		}
	})
	.map(|_| ())
}

/// A product can tell a host that cannot vote from a vote that failed, and
/// the user sees no sheet for a vote the host cannot cast.
#[test]
fn a_people_chain_without_honour_answers_unsupported_without_a_sheet() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain(PEOPLE_METADATA_WITHOUT_HONOUR),
		..Default::default()
	});
	// With an engine installed, only the missing pallet can answer `Unsupported`.
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	assert!(matches!(voted, Err(CallError::<HostHonourVoteError>::Unsupported)), "{voted:?}");
	assert!(platform.honour_reviews.lock().unwrap().is_empty());
}

/// A product learns that the user is not a full person only after the user
/// saw a sheet that states it, so calling `vote` does not probe personhood.
#[test]
fn a_user_in_no_people_ring_sees_a_notice_before_the_product_gets_not_eligible() {
	let mut answers = people_chain(PEOPLE_METADATA);
	answers.extend([
		("chain_getFinalizedHead", format!(r#""0x{}""#, hex::encode([1u8; 32]))),
		("state_getStorage", LIVE_COLLECTION.to_string()),
		// `CurrentRingIndex` is 0, and ring 0 has no keys and no status.
		("state_getStorage", r#""0x00000000""#.to_string()),
		("state_getStorage", "null".to_string()),
		("state_getStorage", "null".to_string()),
	]);
	let platform = Arc::new(StubPlatform { rpc_method_responses: answers, ..Default::default() });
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

/// A product subscribes after its own vote or clear, so with none on this
/// host the subscription reports `None` and ends instead of polling forever.
#[test]
fn a_status_subscription_with_nothing_to_follow_reports_none_and_ends() {
	let (_dir, runtime) = active_runtime(Arc::new(StubPlatform::default()));
	let request = HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
		subject: v01::HonourSubject::Product("chess.dot".to_owned()),
	});

	let statuses = futures::executor::block_on(async {
		let statuses = Honour::status_subscribe(&runtime, &CallContext::default(), request).await;
		futures::select! {
			statuses = statuses.collect::<Vec<_>>().fuse() => statuses,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("the subscription kept polling after `None`")
			}
		}
	});

	assert_eq!(
		statuses,
		[Ok(HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::None))]
	);
}
