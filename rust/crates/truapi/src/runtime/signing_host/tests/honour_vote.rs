use super::*;

use futures::FutureExt;
use parity_scale_codec::Encode;
use truapi::{
	api::Honour,
	versioned::honour::{HostHonourVoteError, HostHonourVoteRequest},
};

/// People metadata from before the runtime gained the `Honour` pallet.
const PEOPLE_METADATA_WITHOUT_HONOUR: &[u8] =
	include_bytes!("../../../../tests/fixtures/paseo-next-v2-metadata.scale");

fn vote_request() -> HostHonourVoteRequest {
	HostHonourVoteRequest::V1(v01::HostHonourVoteRequest {
		subject: v01::HonourSubject::Product("chess.dot".to_owned()),
		direction: v01::HonourDirection::Up,
	})
}

/// A product can tell a host that cannot vote from a vote that failed, and
/// the user sees no sheet for a vote the host cannot cast.
#[test]
fn a_people_chain_without_honour_answers_unsupported_without_a_sheet() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: vec![
			(
				"state_getRuntimeVersion",
				r#"{"specVersion":1000000,"transactionVersion":1}"#.to_string(),
			),
			("chain_getBlockHash", format!(r#""0x{}""#, hex::encode([0u8; 32]))),
			(
				"Metadata_metadata_at_version",
				format!(
					r#""0x{}""#,
					hex::encode(Some(PEOPLE_METADATA_WITHOUT_HONOUR.to_vec()).encode())
				),
			),
		],
		..Default::default()
	});
	let (services, authority) = signing_runtime_with_platform(platform.clone());
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("activation succeeds");
	let runtime = product_runtime(services, authority);
	let cx = CallContext::default();

	let voted = futures::executor::block_on(async {
		futures::select! {
			result = Honour::vote(&runtime, &cx, vote_request()).fuse() => result,
			_ = futures_timer::Delay::new(std::time::Duration::from_secs(30)).fuse() => {
				panic!("the vote waited on a chain read the stub does not answer")
			}
		}
	});

	assert!(matches!(voted, Err(CallError::<HostHonourVoteError>::Unsupported)), "{voted:?}");
	assert!(platform.honour_reviews.lock().unwrap().is_empty());
}
