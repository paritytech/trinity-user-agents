use super::*;
use crate::runtime::personhood::PersonhoodCollection;

use core::{pin::pin, time::Duration};
use std::sync::Mutex;

use futures::{
	StreamExt,
	channel::oneshot,
	future::{self, Either},
};
use parity_scale_codec::Encode;
use sp_crypto_hashing::{blake2_128, twox_128};
use truapi::{
	api::Honour,
	latest::{HonourAction, HonourDirection},
	versioned::honour::{
		HostHonourClearRequest, HostHonourStatusSubscribeItem, HostHonourStatusSubscribeRequest,
		HostHonourVoteError, HostHonourVoteRequest,
	},
};

use crate::{
	durable::FakeChain,
	host_internal::extrinsic::tests::runtime_call_serving_metadata,
	platform::{HonourNotice, HonourSheet, HonourVoteRemoval},
	runtime::{
		honour::{HonourRuntime, point_context, subject_context, subject_id},
		membership::{
			BEST_BLOCK, EntropyRingVrfSigner, MembersChain, RingVrfPublicKey, RingVrfSigner,
			included_member_in_collection, ring_in_collection, signer_with_entropy,
		},
		statement_allowance::extension::Metadata,
	},
	test_support::{
		PEOPLE_METADATA, PEOPLE_METADATA_WITH_CLEAR, PEOPLE_METADATA_WITHOUT_HONOUR, people_chain,
		wait_until,
	},
};

/// The People chain's `Timestamp.Now`, in milliseconds.
const CHAIN_NOW_MILLIS: u64 = 1_780_000_000_000;

/// A change set in which no point of the user is used.
const NO_POINTS: &str = r#"[{"block":"0x01","changes":[]}]"#;

fn chess() -> v01::HonourSubject {
	v01::HonourSubject::DotNs(ProductId::for_test("chess.dot"))
}

fn vote_request() -> HostHonourVoteRequest {
	HostHonourVoteRequest::V1(v01::HostHonourVoteRequest {
		subject: chess(),
		direction: v01::HonourDirection::Up,
	})
}

fn clear_request() -> HostHonourClearRequest {
	HostHonourClearRequest::V1(v01::HostHonourClearRequest { subject: chess() })
}

fn status_request() -> HostHonourStatusSubscribeRequest {
	HostHonourStatusSubscribeRequest::V1(v01::HostHonourStatusSubscribeRequest { subject: chess() })
}

/// Whether `result` is the failure of a call whose product cancelled it.
fn is_cancellation<T, D>(result: &Result<T, CallError<D>>) -> bool {
	matches!(result, Err(CallError::HostFailure { reason }) if reason.contains("cancelled"))
}

fn vote_failure(error: v01::HostHonourVoteError) -> Result<(), CallError<HostHonourVoteError>> {
	Err(CallError::Domain(HostHonourVoteError::V1(error)))
}

fn no_status() -> HostHonourStatusSubscribeItem {
	HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::None)
}

fn pending_up_vote() -> HostHonourStatusSubscribeItem {
	HostHonourStatusSubscribeItem::V1(v01::HostHonourStatusSubscribeItem::Pending {
		action: HonourAction::Vote(HonourDirection::Up),
	})
}

/// `bytes` as a JSON-RPC result.
fn hex_value(bytes: impl AsRef<[u8]>) -> String {
	format!(r#""0x{}""#, hex::encode(bytes))
}

/// The signer of the signed-in user's full-person ring key.
fn user_signer() -> EntropyRingVrfSigner {
	signer_with_entropy(
		RootEntropy::new(ENTROPY).derive_full_person_ring_vrf_entropy(TEST_NETWORK_SUFFIX),
	)
}

/// The signed-in user's full-person ring key.
fn user_member_key() -> [u8; 32] {
	user_signer().member_key().expect("the member key failed to derive").0
}

/// A change set in which the user's point 0 contains an Up
/// vote on `chess.dot`, cast a day before [`CHAIN_NOW_MILLIS`], as `runtime`
/// stores it.
fn up_vote_on_chess(runtime: HonourRuntime) -> String {
	let subject = subject_id(&chess()).expect("chess.dot is not a subject");
	let signer = user_signer();
	let [point, subject_alias] = [point_context(0), subject_context(&subject)]
		.map(|context| signer.alias(&context).expect("the alias failed to derive"));
	let key = [twox_128(b"Honour").as_slice(), &twox_128(b"Points"), &blake2_128(&point), &point]
		.concat();
	// The pallet's vote struct, whose direction 0 is `Honourable`. A runtime
	// with `clear` wraps it in the `Active` variant, index 0.
	let variant: &[u8] = match runtime {
		HonourRuntime::WithoutClear => &[],
		HonourRuntime::WithClear => &[0],
	};
	let vote_time = CHAIN_NOW_MILLIS / 1000 - 86_400;
	let vote = [variant, &subject, &subject_alias, &[0], &vote_time.to_le_bytes()].concat();
	let changes = [[format!("0x{}", hex::encode(key)), format!("0x{}", hex::encode(vote))]];
	serde_json::json!([{ "block": "0x01", "changes": changes }]).to_string()
}

/// The People chain's answers to the reads of a vote up to its sheet, after
/// the ring the user's key is in: the user's points are `points`, a
/// change set, and the chain's time.
fn reads_until_sheet(points: &str) -> Vec<(&'static str, String)> {
	vec![
		("chainHead_v1_storage[]", points.to_string()),
		("chainHead_v1_storage", hex_value(CHAIN_NOW_MILLIS.encode())),
	]
}

/// A People ring whose only key is the user's full-person key.
fn people_ring_with_user() -> MembersChain {
	let chain = MembersChain::empty();
	let collection = PersonhoodCollection::People.ring_collection();
	let member = RingVrfPublicKey(user_member_key());
	let mut entries = ring_in_collection(collection, 0, &[member], 1);
	entries.push(included_member_in_collection(collection, member, 0));
	chain.store(BEST_BLOCK, entries);
	chain
}

/// The People chain's answers to the reads of a confirmed vote up to its
/// registration, on a runtime with `metadata`.
fn reads_until_registration(metadata: &'static [u8]) -> Vec<(&'static str, String)> {
	let runtime_call = |method| {
		let output = runtime_call_serving_metadata(metadata, method);
		(method, hex_value(output.expect("the fixture does not serve the runtime call")))
	};
	// Block 1, as the SCALE header the follow serves.
	let birth_header = [&[0u8; 32][..], &[4], &[0; 65]].concat();
	vec![
		// The time the call is valid from.
		("chainHead_v1_storage", hex_value(CHAIN_NOW_MILLIS.encode())),
		// The extrinsic's birth block and its runtime.
		("chainHead_v1_follow", hex_value([1; 32])),
		("chainHead_v1_header", hex_value(birth_header)),
		runtime_call("Core_version"),
		runtime_call("Metadata_metadata_versions"),
		runtime_call("Metadata_metadata_at_version"),
	]
}

/// A host whose People chain, after its client opens, answers `answers`. The
/// chain's `Honour` pallet has no `clear` call, and the host builds People
/// extrinsics as V5, which `Honour.bestow` must be.
fn host_on(answers: impl IntoIterator<Item = (&'static str, String)>) -> StubPlatform {
	host_with_metadata(PEOPLE_METADATA, answers)
}

/// [`host_on`] over a People runtime with `metadata`.
fn host_with_metadata(
	metadata: &[u8],
	answers: impl IntoIterator<Item = (&'static str, String)>,
) -> StubPlatform {
	let mut rpc_method_responses = people_chain(metadata);
	rpc_method_responses.extend(answers);
	// The test stack's People chain.
	let people =
		crate::platform::ChainExtensionVersion { genesis_hash: [0; 32], extension_version: 0 };
	StubPlatform {
		rpc_method_responses,
		transaction_extension_versions: crate::platform::ExtensionVersionMap {
			chains: vec![people],
		},
		..Default::default()
	}
}

/// A host on whose People chain the only People ring contains the user's key
/// and every point of the user is free. It serves every read of one vote up
/// to its registration.
fn host_with_user_in_ring() -> StubPlatform {
	host_on(
		reads_until_sheet(NO_POINTS)
			.into_iter()
			.chain(reads_until_registration(PEOPLE_METADATA)),
	)
}

/// A signing host with a signed-in user, whose full-person key is in a People
/// ring, and a durable engine serving Honour, which the returned directory
/// contains, and a product runtime on it.
fn active_host(
	platform: Arc<StubPlatform>,
) -> (tempfile::TempDir, Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>) {
	active_host_on(platform, &FakeChain::new(130, 140))
}

/// [`active_host`] with a durable engine that submits to `chain`.
fn active_host_on(
	platform: Arc<StubPlatform>,
	chain: &Arc<FakeChain>,
) -> (tempfile::TempDir, Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>) {
	active_host_with_people(platform, chain, &people_ring_with_user())
}

/// [`active_host_on`] whose People rings are those of `people`.
fn active_host_with_people(
	platform: Arc<StubPlatform>,
	chain: &Arc<FakeChain>,
	people: &MembersChain,
) -> (tempfile::TempDir, Arc<SigningHost>, ProductRuntimeHost<WalletAccountHolder>) {
	let services = crate::runtime::tests::services_on_asset_hub(
		platform,
		crate::test_support::UNSERVED_GENESIS,
	);
	let authority = SigningHost::with_services_and_membership(services.clone(), people.prover());
	let people = services.stack().chains().people.into();
	let registry = crate::runtime::with_honour(crate::durable::DurableRegistry::new(), people);
	let (dir, engine, _timer) = crate::durable::engine_with(chain, registry);
	assert!(services.install_durable_engine(engine));
	futures::executor::block_on(authority.activate_local_session(RootEntropy::new(ENTROPY)))
		.expect("the activation failed");
	(dir, authority.clone(), product_runtime(services, authority))
}

/// A product runtime as [`active_host`] builds it.
fn active_runtime(
	platform: Arc<StubPlatform>,
) -> (tempfile::TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let (dir, _, runtime) = active_host(platform);
	(dir, runtime)
}

/// A product runtime of a user whose key no People ring holds.
fn active_runtime_without_personhood(
	platform: Arc<StubPlatform>,
) -> (tempfile::TempDir, ProductRuntimeHost<WalletAccountHolder>) {
	let chain = FakeChain::new(130, 140);
	let (dir, _, runtime) = active_host_with_people(platform, &chain, &MembersChain::empty());
	(dir, runtime)
}

/// Fails the test when `call` does not finish in 30 seconds, which happens
/// when it waits on a chain read the stub does not answer.
fn run_with_timeout<T>(call: impl Future<Output = T>) -> T {
	futures::executor::block_on(crate::time::within(Duration::from_secs(30), call))
		.expect("the call did not finish in 30 seconds")
}

/// Polls `call` until `condition` is true, and fails the test when `call`
/// finishes first.
async fn wait_during(call: &mut (impl Future + Unpin), condition: impl Fn() -> bool) {
	let condition = async {
		while !condition() {
			futures_timer::Delay::new(Duration::from_millis(1)).await;
		}
	};
	if let Either::Left(_) = future::select(call, pin!(condition)).await {
		panic!("the call finished before the condition was true");
	}
}

fn vote(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> Result<(), CallError<HostHonourVoteError>> {
	run_with_timeout(Honour::vote(runtime, &CallContext::default(), vote_request())).map(drop)
}

fn honour_sheets(platform: &StubPlatform) -> Vec<(HonourAction, HonourSheet)> {
	let reviews = platform.honour_reviews.lock().unwrap();
	reviews.iter().map(|review| (review.action, review.sheet.clone())).collect()
}

/// Whether the first read after the user's confirmation waits for
/// `honour_registration_gate`.
fn registration_read_waits(platform: &StubPlatform) -> bool {
	platform.honour_registration_gate.lock().unwrap().is_none() &&
		platform.rpc_method_responses_gate.lock().unwrap().is_none()
}

/// The first status a product subscribed to `chess.dot` receives.
async fn read_first_status(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> HostHonourStatusSubscribeItem {
	Honour::status_subscribe(runtime, &CallContext::default(), status_request())
		.await
		.next()
		.await
		.expect("the subscription ended without a status")
		.expect("the status failed to read")
}

fn first_status(
	runtime: &ProductRuntimeHost<WalletAccountHolder>,
) -> HostHonourStatusSubscribeItem {
	run_with_timeout(read_first_status(runtime))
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

	let vote_result = vote(&runtime);

	assert_eq!(vote_result, Err(CallError::Unsupported));
	assert!(platform.honour_reviews.lock().unwrap().is_empty());
}

/// A malformed subject depends only on the call, so the host rejects it
/// without a sheet. A name under a TLD the stack does not serve is not a
/// dotNS name.
#[test]
fn malformed_subject_rejection() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain(PEOPLE_METADATA),
		..Default::default()
	});
	let (_dir, runtime) = active_runtime(platform.clone());
	let subjects = [
		v01::HonourSubject::Tag("Rust".to_owned()),
		v01::HonourSubject::Item {
			scope: ProductId::for_test("localhost:3000"),
			id: "item-8f3a".to_owned(),
		},
		v01::HonourSubject::DotNs(ProductId::for_test("example.com")),
	];

	for subject in subjects {
		let request = HostHonourVoteRequest::V1(v01::HostHonourVoteRequest {
			subject,
			direction: v01::HonourDirection::Up,
		});
		let vote_result =
			run_with_timeout(Honour::vote(&runtime, &CallContext::default(), request)).map(drop);
		assert_eq!(vote_result, vote_failure(v01::HostHonourVoteError::InvalidSubject));
	}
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

	let clear_result =
		run_with_timeout(Honour::clear(&runtime, &CallContext::default(), clear_request()));

	assert_eq!(clear_result, Err(CallError::Unsupported));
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

#[test]
fn clear_without_session_denial() {
	let (services, authority) = signing_runtime_with_platform(Arc::new(StubPlatform::default()));
	let runtime = product_runtime(services, authority);

	let clear_result =
		run_with_timeout(Honour::clear(&runtime, &CallContext::default(), clear_request()));

	assert_eq!(clear_result, Err(CallError::Denied));
}

/// Without a signed-in session no vote of the product exists, so the
/// subscription ends after `Denied`.
#[test]
fn status_subscription_without_session_denial() {
	let (services, authority) = signing_runtime_with_platform(Arc::new(StubPlatform::default()));
	let runtime = product_runtime(services, authority);

	let statuses = run_with_timeout(async {
		Honour::status_subscribe(&runtime, &CallContext::default(), status_request())
			.await
			.collect::<Vec<_>>()
			.await
	});

	assert_eq!(statuses, [Err(CallError::Denied)]);
}

/// A product learns that the user is not a full person only after the user
/// saw a sheet that states it, so calling `vote` does not probe personhood.
#[test]
fn not_eligible_after_notice_sheet() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: people_chain(PEOPLE_METADATA),
		..Default::default()
	});
	let (_dir, runtime) = active_runtime_without_personhood(platform.clone());

	let vote_result = vote(&runtime);

	assert_eq!(vote_result, vote_failure(v01::HostHonourVoteError::NotEligible));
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
		rpc_method_responses: people_chain(PEOPLE_METADATA),
		honour_declined: true,
		..Default::default()
	});
	let (_dir, runtime) = active_runtime_without_personhood(platform.clone());

	let vote_result = vote(&runtime);

	assert_eq!(vote_result, vote_failure(v01::HostHonourVoteError::Declined));
}

/// A product learns that the user already voted on the subject only after the
/// user saw a notice that states it, so calling `vote` does not probe votes.
#[test]
fn already_voted_after_notice_sheet() {
	let platform =
		Arc::new(host_on(reads_until_sheet(&up_vote_on_chess(HonourRuntime::WithoutClear))));
	let (_dir, runtime) = active_runtime(platform.clone());

	let vote_result = vote(&runtime);

	assert_eq!(vote_result, vote_failure(v01::HostHonourVoteError::AlreadyVoted));
	assert_eq!(
		honour_sheets(&platform),
		[(
			HonourAction::Vote(HonourDirection::Up),
			HonourSheet::Notice { reason: HonourNotice::AlreadyVoted },
		)]
	);
}

/// A declined notice of a vote on the user's votes hands the product
/// `Declined` rather than the reason.
#[test]
fn already_voted_notice_decline() {
	let platform = Arc::new(StubPlatform {
		honour_declined: true,
		..host_on(reads_until_sheet(&up_vote_on_chess(HonourRuntime::WithoutClear)))
	});
	let (_dir, runtime) = active_runtime(platform.clone());

	let vote_result = vote(&runtime);

	assert_eq!(vote_result, vote_failure(v01::HostHonourVoteError::Declined));
}

/// A product subscribes after its own vote or clear, so with none on this
/// host the subscription reports `None` and ends instead of polling forever.
#[test]
fn status_subscription_end_after_none() {
	let (_dir, runtime) = active_runtime(Arc::new(StubPlatform::default()));

	let statuses = run_with_timeout(async {
		Honour::status_subscribe(&runtime, &CallContext::default(), status_request())
			.await
			.collect::<Vec<_>>()
			.await
	});

	assert_eq!(statuses, [Ok(no_status())]);
}

/// A vote the user confirms is registered, so a product that subscribes
/// after its vote sees it pending instead of `None`.
#[test]
fn vote_confirmation_pending_status() {
	let platform = Arc::new(host_with_user_in_ring());
	let (_dir, runtime) = active_runtime(platform.clone());

	let vote_result = vote(&runtime);

	let up = HonourAction::Vote(HonourDirection::Up);
	assert_eq!(
		(vote_result, honour_sheets(&platform), first_status(&runtime)),
		(Ok(()), vec![(up, HonourSheet::Confirm { removal: None })], pending_up_vote()),
	);
}

/// The vote is submitted as `Honour.bestow` on the subject's id, with the
/// user's first free point, the confirmed direction and the chain's time.
#[test]
fn vote_bestow_call() {
	let chain = FakeChain::new(130, 140);
	let (_dir, _, runtime) = active_host_on(Arc::new(host_with_user_in_ring()), &chain);

	assert_eq!(vote(&runtime), Ok(()));
	wait_until(|| !chain.state().submitted.is_empty(), "the vote was not submitted");

	let metadata = Metadata::decode(PEOPLE_METADATA).unwrap();
	let bestow = metadata.call_indices("Honour", "bestow").unwrap();
	// blake2_256("honour/subject/dotns:chess.dot"), point 0, `Honourable`.
	let subject =
		hex::decode("4e30d167e62d6b44fb601c5cb285de76b2226a3baa138f19633dc65fb01c24f9").unwrap();
	let valid_from = (CHAIN_NOW_MILLIS / 1000).to_le_bytes();
	let call = [bestow.as_slice(), &subject, &[0, 0], &valid_from].concat();
	let submitted = chain.state().submitted[0].bytes().to_vec();
	assert_eq!(hex::encode(&submitted[submitted.len() - call.len()..]), hex::encode(call));
}

/// On a runtime with `clear`, a clear of the user's vote on the subject is
/// submitted as `Honour.clear` of the point with the vote, at the chain's time,
/// after a sheet that names the vote it removes.
#[test]
fn clear_call() {
	let chain = FakeChain::new(130, 140);
	let reads = reads_until_sheet(&up_vote_on_chess(HonourRuntime::WithClear))
		.into_iter()
		.chain(reads_until_registration(PEOPLE_METADATA_WITH_CLEAR));
	let people =
		crate::platform::ChainExtensionVersion { genesis_hash: [0; 32], extension_version: 1 };
	let platform = Arc::new(StubPlatform {
		// This runtime lists `HonourAuth` in its individuality pipeline, version 1.
		transaction_extension_versions: crate::platform::ExtensionVersionMap {
			chains: vec![people],
		},
		..host_with_metadata(PEOPLE_METADATA_WITH_CLEAR, reads)
	});
	let (_dir, _, runtime) = active_host_on(platform.clone(), &chain);

	let clear_result =
		run_with_timeout(Honour::clear(&runtime, &CallContext::default(), clear_request()));
	assert_eq!(clear_result.map(drop), Ok(()));
	wait_until(|| !chain.state().submitted.is_empty(), "the clear was not submitted");

	let metadata = Metadata::decode(PEOPLE_METADATA_WITH_CLEAR).unwrap();
	let clear = metadata.call_indices("Honour", "clear").unwrap();
	let valid_from = (CHAIN_NOW_MILLIS / 1000).to_le_bytes();
	let call = [clear.as_slice(), &[0], &valid_from].concat();
	let submitted = chain.state().submitted[0].bytes().to_vec();
	let removal = HonourVoteRemoval::SameSubject {
		direction: HonourDirection::Up,
		vote_time: CHAIN_NOW_MILLIS / 1000 - 86_400,
	};
	assert_eq!(
		(hex::encode(&submitted[submitted.len() - call.len()..]), honour_sheets(&platform)),
		(
			hex::encode(call),
			vec![(HonourAction::Clear, HonourSheet::Confirm { removal: Some(removal) })]
		)
	);
}

/// The chain may not show a pending vote yet, so a second vote on its subject
/// gets `InProgress` and the user sees no sheet for it.
#[test]
fn vote_during_pending_vote_in_progress() {
	// The second vote opens a People chain client of its own, and these reads
	// serve it should it read.
	let platform = Arc::new(host_on(
		reads_until_sheet(NO_POINTS)
			.into_iter()
			.chain(reads_until_registration(PEOPLE_METADATA))
			.chain(people_chain(PEOPLE_METADATA))
			.chain(reads_until_sheet(NO_POINTS)),
	));
	let (_dir, runtime) = active_runtime(platform.clone());
	assert_eq!(vote(&runtime), Ok(()));

	let second_vote_result = vote(&runtime);

	assert_eq!(
		(second_vote_result, honour_sheets(&platform).len()),
		(vote_failure(v01::HostHonourVoteError::InProgress), 1),
	);
}

/// A vote the user declines on the confirm sheet is not submitted, so the
/// product learns `Declined` and finds no vote on the subject.
#[test]
fn vote_decline_without_registration() {
	let platform = Arc::new(StubPlatform { honour_declined: true, ..host_with_user_in_ring() });
	let (_dir, runtime) = active_runtime(platform.clone());

	let vote_result = vote(&runtime);

	assert_eq!(
		(vote_result, honour_sheets(&platform), first_status(&runtime)),
		(
			vote_failure(v01::HostHonourVoteError::Declined),
			vec![(HonourAction::Vote(HonourDirection::Up), HonourSheet::Confirm { removal: None })],
			no_status(),
		)
	);
}

/// A cancel while the sheet is open ends it, so a confirmation that comes
/// after the cancel doesn't cast the vote.
#[test]
fn vote_cancel_before_confirmation() {
	let (release, gate) = oneshot::channel();
	let platform = Arc::new(StubPlatform {
		honour_confirmation_gate: Mutex::new(Some(gate)),
		..host_with_user_in_ring()
	});
	let (_dir, runtime) = active_runtime(platform.clone());
	let cx = CallContext::default();

	let vote_result = run_with_timeout(async {
		let mut vote = pin!(Honour::vote(&runtime, &cx, vote_request()));
		wait_during(&mut vote, || !honour_sheets(&platform).is_empty()).await;
		cx.cancel().cancel();
		// The cancel may already have closed the sheet and dropped the gate.
		let _ = release.send(());
		vote.await
	});

	assert!(is_cancellation(&vote_result));
	assert_eq!(first_status(&runtime), no_status());
}

/// A call cancelled while it waits behind another call's open sheet stops
/// before it reads the user's points.
#[test]
fn queued_vote_cancel_before_points_read() {
	let (release, gate) = oneshot::channel();
	let reads = reads_until_sheet(NO_POINTS);
	let platform = Arc::new(StubPlatform {
		honour_declined: true,
		honour_confirmation_gate: Mutex::new(Some(gate)),
		// The second client and reads serve the queued call, should it read.
		..host_on(reads.clone().into_iter().chain(people_chain(PEOPLE_METADATA)).chain(reads))
	});
	let (_dir, runtime) = active_runtime(platform.clone());
	let (first_cx, queued_cx) = (CallContext::default(), CallContext::default());

	let (first_result, queued_result) = run_with_timeout(async {
		let mut first = pin!(Honour::vote(&runtime, &first_cx, vote_request()));
		wait_during(&mut first, || !honour_sheets(&platform).is_empty()).await;
		let mut queued = pin!(Honour::vote(&runtime, &queued_cx, vote_request()));
		// The first poll starts the call's task, which waits behind the sheet.
		assert!(futures::poll!(&mut queued).is_pending());
		queued_cx.cancel().cancel();
		release.send(()).expect("the sheet closed before its answer");
		futures::join!(first, queued)
	});

	assert!(is_cancellation(&queued_result));
	assert_eq!(
		(
			first_result.map(drop),
			honour_sheets(&platform).len(),
			points_reads(&platform),
		),
		(vote_failure(v01::HostHonourVoteError::Declined), 1, 1),
	);
}

/// How many times `platform` was asked for the user's points: the reads of
/// several storage keys, which the hub splits, that start with the first key.
fn points_reads(platform: &StubPlatform) -> usize {
	let sent = platform.sent_rpc.lock().unwrap();
	let requests = sent.iter().filter_map(|request| serde_json::from_str(request).ok());
	let batches: Vec<serde_json::Value> = requests
		.filter(|request: &serde_json::Value| {
			request["method"] == "chainHead_v1_storage" &&
				request["params"][2].as_array().is_some_and(|keys| keys.len() > 1)
		})
		.collect();
	batches.iter().filter(|batch| batch["params"][2][0] == batches[0]["params"][2][0]).count()
}

/// A status read during a confirmed vote's registration reports that vote,
/// not the status before it.
#[test]
fn status_read_during_registration_wait() {
	let (release, gate) = oneshot::channel();
	let platform = Arc::new(StubPlatform {
		honour_registration_gate: Mutex::new(Some(gate)),
		..host_with_user_in_ring()
	});
	let (_dir, runtime) = active_runtime(platform.clone());
	let cx = CallContext::default();

	let (is_status_late, status, vote_result) = run_with_timeout(async {
		let mut vote = pin!(Honour::vote(&runtime, &cx, vote_request()));
		wait_during(&mut vote, || registration_read_waits(&platform)).await;
		let status = pin!(read_first_status(&runtime));
		let delay = futures_timer::Delay::new(Duration::from_millis(200));
		let early_status = future::select(status, delay).await;
		release.send(()).expect("the registration stopped waiting for the gate");
		let (is_status_late, status) = match early_status {
			Either::Left((status, _)) => (false, status),
			Either::Right(((), status)) => (true, status.await),
		};
		(is_status_late, status, vote.await.map(drop))
	});

	assert_eq!((is_status_late, status, vote_result), (true, pending_up_vote(), Ok(())));
}

/// The work between the confirmation and the registration has a deadline, so
/// a People chain that stops answering fails the vote instead of stalling the
/// product and every status read.
#[test]
fn registration_timeout_unreachable() {
	let (_release, gate) = oneshot::channel::<()>();
	let platform = Arc::new(StubPlatform {
		honour_registration_gate: Mutex::new(Some(gate)),
		..host_with_user_in_ring()
	});
	let (_dir, host, runtime) = active_host(platform);
	host.wallet.set_honour_registration_timeout(Duration::from_millis(100));

	let vote_result = vote(&runtime);

	assert_eq!(
		(vote_result, first_status(&runtime)),
		(vote_failure(v01::HostHonourVoteError::Unreachable), no_status()),
	);
}

/// The user's confirmation decides the vote, so the host still submits it
/// when the product drops the call after the user confirms, and the
/// product's next status read reports it.
#[test]
fn vote_after_call_drop() {
	let (release, gate) = oneshot::channel();
	let platform = Arc::new(StubPlatform {
		honour_registration_gate: Mutex::new(Some(gate)),
		..host_with_user_in_ring()
	});
	let (_dir, runtime) = active_runtime(platform.clone());

	let cx = CallContext::default();
	run_with_timeout(async {
		let mut vote = pin!(Honour::vote(&runtime, &cx, vote_request()));
		wait_during(&mut vote, || registration_read_waits(&platform)).await;
	});
	release.send(()).expect("the registration stopped waiting for the gate");
	wait_until(
		|| first_status(&runtime) == pending_up_vote(),
		"the confirmed vote was not registered",
	);

	assert_eq!(
		honour_sheets(&platform),
		[(HonourAction::Vote(HonourDirection::Up), HonourSheet::Confirm { removal: None })]
	);
}
