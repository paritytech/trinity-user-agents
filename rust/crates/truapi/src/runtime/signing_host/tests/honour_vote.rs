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

use crate::{
	host_internal::extrinsic::tests::runtime_call_serving_metadata,
	platform::{HonourNotice, HonourSheet},
	runtime::statement_allowance::{
		CollectionCandidate, FixedPersonhoodSigner, PersonhoodSigner,
		collection::PersonhoodCollection,
	},
	test_support::wait_until,
};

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

/// The People chain's `Timestamp.Now`, in milliseconds.
const CHAIN_NOW_MILLIS: u64 = 1_780_000_000_000;

/// The signed-in user's full-person ring key.
fn user_member_key() -> [u8; 32] {
	let entropy =
		RootEntropy::new(ENTROPY).derive_full_person_ring_vrf_entropy(TEST_NETWORK_SUFFIX);
	let candidates = [CollectionCandidate { collection: PersonhoodCollection::People, entropy }];
	let signer = futures::executor::block_on(FixedPersonhoodSigner::new(&candidates))
		.expect("the ring VRF prover failed to load");
	signer
		.member(PersonhoodCollection::People)
		.expect("the member key failed to derive")
}

/// A People chain with `Honour` from before PR 257, whose only People ring
/// contains the signed-in user's key and on which every point of the user is
/// free. It serves every read of a vote up to its registration.
fn people_chain_with_user_in_ring() -> Vec<(&'static str, String)> {
	let hex_value = |bytes: Vec<u8>| format!(r#""0x{}""#, hex::encode(bytes));
	let runtime_call = |method| {
		let output = runtime_call_serving_metadata(PEOPLE_METADATA, method);
		(method, hex_value(output.expect("the fixture serves the runtime call")))
	};
	let finalized_head = ("chain_getFinalizedHead", hex_value(vec![1; 32]));
	let zero_hash = format!("0x{}", hex::encode([0u8; 32]));
	let birth_header = serde_json::json!({
		"parentHash": zero_hash,
		"number": "0x1",
		"stateRoot": zero_hash,
		"extrinsicsRoot": zero_hash,
		"digest": {"logs": []},
	});
	let now = ("state_getStorage", hex_value(CHAIN_NOW_MILLIS.encode()));
	let mut answers = people_chain(PEOPLE_METADATA);
	answers.extend([
		finalized_head.clone(),
		("state_getStorage", LIVE_COLLECTION.to_string()),
		// `CurrentRingIndex` is 0, and ring 0 has one page with the user's key
		// and no status.
		("state_getStorage", r#""0x00000000""#.to_string()),
		("state_getStorage", hex_value(vec![user_member_key()].encode())),
		("state_getStorage", "null".to_string()),
		("state_getStorage", "null".to_string()),
		("state_queryStorageAt", r#"[{"block":"0x01","changes":[]}]"#.to_string()),
		now.clone(),
		// After the confirm sheet: ring 0 has no root, so its revision is 0,
		// and the time the call is valid from.
		("state_getStorage", "null".to_string()),
		now,
		// The extrinsic's birth block and its runtime.
		finalized_head,
		("chain_getHeader", birth_header.to_string()),
		runtime_call("Core_version"),
		runtime_call("Metadata_metadata_versions"),
		runtime_call("Metadata_metadata_at_version"),
	]);
	answers
}

/// A host over [`people_chain_with_user_in_ring`] that builds People
/// extrinsics as V5, which `Honour.bestow` must be.
fn host_with_user_in_ring() -> StubPlatform {
	// The test stack's People chain.
	let people =
		crate::platform::ChainExtensionVersion { genesis_hash: [0; 32], extension_version: 0 };
	StubPlatform {
		rpc_method_responses: people_chain_with_user_in_ring(),
		extension_versions: crate::platform::ExtensionVersionMap { chains: vec![people] },
		..Default::default()
	}
}

/// A product runtime with a signed-in user and a durable engine serving
/// Honour, which the returned directory contains.
fn active_runtime(
	platform: Arc<StubPlatform>,
) -> (tempfile::TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let (services, authority) = signing_runtime_with_platform(platform);
	let (dir, db) = crate::store::open_temporary_core_db();
	let people = services.stack().chains().people.into();
	let registry = crate::runtime::with_honour(crate::durable::DurableRegistry::new(), people);
	assert!(services.install_durable_engine(crate::durable::engine_on(db, registry)));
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

/// Every Honour sheet the user saw, with the action it was shown for.
fn honour_sheets(platform: &StubPlatform) -> Vec<(HonourAction, HonourSheet)> {
	let reviews = platform.honour_reviews.lock().unwrap();
	reviews.iter().map(|review| (review.action, review.sheet.clone())).collect()
}

/// The first status a product subscribed to the vote's subject receives.
fn first_status(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> HostHonourStatusSubscribeItem {
	let request = HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest {
		subject: v01::HonourSubject::Product(ProductId::for_test("chess.dot")),
	});
	run_with_timeout(async {
		Honour::status_subscribe(runtime, &CallContext::default(), request)
			.await
			.next()
			.await
	})
	.expect("the subscription ended without a status")
	.expect("the status failed to read")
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
	assert_eq!(
		honour_sheets(&platform),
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

/// A vote the user confirms is registered, so a product that subscribes
/// after its vote sees it pending instead of `None`.
#[test]
fn vote_confirmation_pending_status() {
	let platform = Arc::new(host_with_user_in_ring());
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	let up = HonourAction::Vote(HonourDirection::Up);
	assert_eq!(
		(voted, honour_sheets(&platform), first_status(&runtime)),
		(
			Ok(()),
			vec![(up, HonourSheet::Confirm { removed: None })],
			HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::Pending {
				action: up
			}),
		)
	);
}

/// A vote the user declines on the confirm sheet is not submitted, so the
/// product learns `Declined` and finds no vote on the subject.
#[test]
fn vote_decline_without_registration() {
	let platform = Arc::new(StubPlatform { honour_declined: true, ..host_with_user_in_ring() });
	let (_dir, runtime) = active_runtime(platform.clone());

	let voted = vote(&runtime);

	assert_eq!(
		(voted, honour_sheets(&platform), first_status(&runtime)),
		(
			Err(CallError::Domain(HostHonourVoteError::V1(v01::HostHonourVoteError::Declined))),
			vec![(HonourAction::Vote(HonourDirection::Up), HonourSheet::Confirm { removed: None })],
			HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::None),
		)
	);
}

/// The user's confirmation decides the vote, so a vote still goes through
/// when the product cancels the call after the user confirms.
#[test]
fn vote_cancel_after_confirmation() {
	let cx = CallContext::default();
	let cancel = cx.cancel().clone();
	let platform = Arc::new(StubPlatform {
		on_honour_review: Some(Arc::new(move || cancel.cancel())),
		..host_with_user_in_ring()
	});
	let (_dir, runtime) = active_runtime(platform.clone());

	run_with_timeout(Honour::vote(&runtime, &cx, vote_request())).unwrap_err();
	let up = HonourAction::Vote(HonourDirection::Up);
	let pending = HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::Pending {
		action: up,
	});
	wait_until(|| first_status(&runtime) == pending, "the confirmed vote was not registered");

	assert_eq!(honour_sheets(&platform), [(up, HonourSheet::Confirm { removed: None })]);
}
