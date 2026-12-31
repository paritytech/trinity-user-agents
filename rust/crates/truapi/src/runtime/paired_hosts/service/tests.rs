use std::sync::Mutex;

use futures::{
	FutureExt,
	channel::{mpsc, oneshot},
	future::{BoxFuture, Either},
};

use super::*;
use crate::{
	PairingCode,
	host_logic::{
		root_entropy::RootEntropy,
		sso::pairing::{self, VersionedHandshakeProposal, latest, v3},
		statement_store::SUBMIT_STATEMENT_METHOD,
	},
	platform::{PairHostReview, PairingProposalMetadata},
	runtime::{
		HostRole, LocalActivation,
		signing_host::SigningHost,
		tests::{self as runtime_tests, ENTROPY},
	},
	test_support::{self, StubPlatform, recorded_rpc_method_count},
};

mod device_sync;

const OTHER_ENTROPY: [u8; 16] = [0xcd; 16];

/// One call the service made for a paired host's statement slot.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SlotCall {
	Allocate {
		peer: PairedSsoPeer,
		/// Statements the wallet had submitted when the slot was asked for.
		statements_submitted: usize,
	},
	Release(PairedSsoPeer),
}

struct RecordingSlots {
	calls: Mutex<Vec<SlotCall>>,
	refusal: Option<PairedHostSlotError>,
	/// Awaited once, inside the next allocation.
	during_allocation: Mutex<Option<BoxFuture<'static, ()>>>,
	/// Awaited once, inside the next release.
	during_release: Mutex<Option<BoxFuture<'static, ()>>>,
	sent_rpc: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl PairedHostSlots for RecordingSlots {
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError> {
		self.calls.lock().unwrap().push(SlotCall::Allocate {
			peer,
			statements_submitted: recorded_rpc_method_count(
				&self.sent_rpc,
				SUBMIT_STATEMENT_METHOD,
			),
		});
		let during_allocation = self.during_allocation.lock().unwrap().take();
		if let Some(during_allocation) = during_allocation {
			during_allocation.await;
		}
		self.refusal.clone().map_or(Ok(()), Err)
	}

	async fn release(&self, peer: PairedSsoPeer) {
		self.calls.lock().unwrap().push(SlotCall::Release(peer));
		let during_release = self.during_release.lock().unwrap().take();
		if let Some(during_release) = during_release {
			during_release.await;
		}
	}
}

/// A signing host with an active wallet from [`ENTROPY`], a core database, and
/// slots that record what they are asked.
struct Fixture {
	platform: Arc<StubPlatform>,
	signing_host: Arc<SigningHost>,
	slots: Arc<RecordingSlots>,
	peer: PairedSsoPeer,
}

impl Fixture {
	/// A fixture over `platform` whose slots refuse with `refusal`.
	fn new(platform: StubPlatform, refusal: Option<PairedHostSlotError>) -> Self {
		let stack = test_support::signed_test_stack();
		let platform = Arc::new(StubPlatform {
			unreachable_genesis: Some(stack.chains().asset_hub),
			..platform
		});
		let services = runtime_tests::services_on_stack(
			platform.clone(),
			stack,
			crate::latest::HostPlatform::Ios,
		);
		let signing_host = runtime_tests::active_signing_host_with(services);
		signing_host
			.paired_hosts()
			.services
			.install_core_db(crate::store::open_memory_core_db())
			.expect("the database installs once");
		let slots = Arc::new(RecordingSlots {
			calls: Mutex::new(Vec::new()),
			refusal,
			during_allocation: Mutex::new(None),
			during_release: Mutex::new(None),
			sent_rpc: platform.sent_rpc.clone(),
		});
		assert!(
			signing_host.paired_hosts().install_slots(slots.clone()),
			"the slots install once"
		);
		Self { platform, signing_host, slots, peer: test_support::paired_peer() }
	}

	/// A fixture whose statement store answers each submission in turn with
	/// the next status of `submissions`.
	fn accepting(submissions: &[&str]) -> Self {
		Self::new(
			StubPlatform {
				rpc_method_responses: test_support::statement_submissions(submissions),
				..Default::default()
			},
			None,
		)
	}

	fn hosts(&self) -> &Arc<PairedHosts> {
		self.signing_host.paired_hosts()
	}

	fn hold_answer(&self) -> oneshot::Sender<()> {
		let (send_answer, answer_held) = oneshot::channel();
		let answer_gate = self.platform.rpc_method_responses_gate.clone();
		*self.slots.during_allocation.lock().unwrap() =
			Some(async move { *answer_gate.lock().unwrap() = Some(answer_held) }.boxed());
		send_answer
	}

	fn code(&self) -> PairingCode {
		let deeplink = test_support::pairing_deeplink_with(self.peer, self.hosts().services.stack().clone());
		PairingCode::from_deeplink(&deeplink).unwrap()
	}

	fn pair(&self) -> Result<PairHostOutcome, PairHostError> {
		futures::executor::block_on(self.hosts().pair(self.code()))
	}

	fn unpair(&self, peer: PairedSsoPeer) -> Result<Unpaired, UnpairHostError> {
		futures::executor::block_on(self.hosts().unpair(peer))
	}

	fn paired(&self) -> Vec<PairedSsoPeer> {
		futures::executor::block_on(self.hosts().list())
			.expect("the paired hosts are read")
			.into_iter()
			.map(|host| host.peer)
			.collect()
	}

	fn slot_calls(&self) -> Vec<SlotCall> {
		self.slots.calls.lock().unwrap().clone()
	}

	/// What the pairing host reads from each statement the wallet submitted,
	/// oldest first.
	fn handshake_answers(&self) -> Vec<HandshakeOutcome> {
		self.platform
			.submitted_statements()
			.into_iter()
			.map(|verified| {
				let answer = pairing::decode_app_handshake_data(&verified.data)
					.unwrap()
					.decrypt(test_support::PEER_ENCRYPTION_SECRET)
					.unwrap();
				match answer {
					latest::HandshakeAnswer::Pending(_) => HandshakeOutcome::Pending,
					latest::HandshakeAnswer::Success(_) => HandshakeOutcome::Paired,
					latest::HandshakeAnswer::Failed(reason) => HandshakeOutcome::Failed(reason),
				}
			})
			.collect()
	}

	/// Stores a host for the wallet from `entropy` without pairing it, under
	/// another name than its pairing code carries.
	async fn store_host(
		&self,
		entropy: [u8; 16],
		peer: PairedSsoPeer,
		paired_at: u64,
	) -> PairedHost {
		let wallet = RootEntropy::new(entropy).derive_root_keypair().unwrap().public.to_bytes();
		let metadata = PairingProposalMetadata {
			host_name: Some("Polkadot Web, as first paired".to_string()),
			..Default::default()
		};
		let db = self.hosts().services.core_db().unwrap();
		db.write(move |tx| Ok(store::insert(tx, &wallet, peer, metadata, paired_at)?))
			.await
			.expect("the host is stored")
	}

	async fn store_synced_host(&self, peer: PairedSsoPeer) -> PairedHost {
		let host = self.store_host(ENTROPY, peer, 10).await;
		let id = host.pairing_id;
		self.hosts().advance_device_sync_checkpoint(id, 42).await.unwrap();
		self.hosts().save_device_sync_offer(id, "original".to_string()).await.unwrap();
		host
	}
}

/// What a pairing host reads from one handshake answer.
#[derive(Debug, PartialEq, Eq)]
enum HandshakeOutcome {
	Pending,
	Paired,
	Failed(String),
}

/// Why an answer the statement store ignored did not reach the pairing host.
const ANSWER_NOT_ACCEPTED: &str = r#"statement_submit not accepted: {"status":"ignored"}"#;

const OTHER_PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [0x51; 32], encryption_public_key: [0x62; 32] };

#[test]
fn an_approved_host_gets_its_slot_before_its_answer() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let mut changes = fixture.hosts().observe();

	let stack = fixture.hosts().services.stack().id().to_owned();
	let code = test_support::pairing_code(VersionedHandshakeProposal::V3(v3::HandshakeProposal {
		device: fixture.peer,
		metadata: v3::Metadata(vec![
			v3::MetadataEntry { key: v3::MetadataKey::HostName, value: "Polkadot Web".to_string() },
			v3::MetadataEntry { key: v3::MetadataKey::Stack, value: stack.clone() },
		]),
	}));
	let outcome = futures::executor::block_on(fixture.hosts().pair(code)).unwrap();
	let metadata = PairingProposalMetadata {
		host_name: Some("Polkadot Web".to_string()),
		stack: Some(stack),
		..Default::default()
	};

	let PairHostOutcome::Paired { host } = &outcome else {
		panic!("expected a new pairing, got {outcome:?}")
	};
	assert_eq!(
		(
			host.peer,
			host.metadata.clone(),
			fixture.platform.pair_host_reviews.lock().unwrap().clone(),
			fixture.slot_calls(),
			fixture.handshake_answers(),
			futures::executor::block_on(fixture.hosts().list()).unwrap(),
			changes.next().now_or_never(),
		),
		(
			fixture.peer,
			metadata.clone(),
			vec![PairHostReview { peer: fixture.peer, metadata }],
			vec![SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 }],
			vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired],
			vec![host.clone()],
			Some(Some(PairedHostChange::Added(host.clone()))),
		)
	);
}

/// The screen that started a pairing can close while the core pairs. The user
/// has approved by then, so the host still pairs, and whoever follows the
/// paired hosts hears of it.
#[test]
fn an_approved_pairing_finishes_without_its_caller() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let (allocation_started, allocation_starts) = oneshot::channel();
	let (finish_allocation, allocation_held) = oneshot::channel::<()>();
	*fixture.slots.during_allocation.lock().unwrap() = Some(
		async move {
			let _ = allocation_started.send(());
			let _ = allocation_held.await;
		}
		.boxed(),
	);
	let mut changes = fixture.hosts().observe();

	let added = test_support::finish(SCRIPT_LIMIT, async {
		let pairing = Box::pin(fixture.hosts().pair(fixture.code()));
		match futures::future::select(pairing, allocation_starts).await {
			Either::Left((outcome, _)) => panic!("pairing ended before its slot: {outcome:?}"),
			Either::Right((_, pairing)) => drop(pairing),
		}
		let _ = finish_allocation.send(());
		changes.next().await
	});

	let added = added.map(|change| match change {
		PairedHostChange::Added(host) => host.peer,
		PairedHostChange::Removed { .. } => panic!("expected a host added, got {change:?}"),
	});
	assert_eq!(
		(added, fixture.paired(), fixture.handshake_answers()),
		(
			Some(fixture.peer),
			vec![fixture.peer],
			vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired],
		)
	);
}

/// A pairing that fails takes back the record and the slot it gave. Two
/// approved pairings of one host that ran at once could undo each other that
/// way, so each holds the next off until it ends.
#[test]
fn an_approved_pairing_holds_the_next_off_until_it_ends() {
	// Neither "new" nor "known", so the answer is rejected and taken back.
	let fixture = Fixture::accepting(&["new", "ignored", "new"]);
	let reporting_the_next_held_off = |report: oneshot::Sender<bool>| {
		let hosts = fixture.hosts().clone();
		let reporting = async move {
			assert!(
				hosts.list().await.unwrap().is_empty(),
				"slot callbacks must be able to check which hosts are still paired"
			);
			let _ = report.send(hosts.pairing.try_lock().is_none());
		};
		Some(reporting.boxed())
	};
	let (allocating, mut held_off_while_allocating) = oneshot::channel();
	let (taking_back, mut held_off_while_taking_back) = oneshot::channel();
	*fixture.slots.during_allocation.lock().unwrap() = reporting_the_next_held_off(allocating);
	*fixture.slots.during_release.lock().unwrap() = reporting_the_next_held_off(taking_back);

	let unanswered =
		test_support::finish(SCRIPT_LIMIT, fixture.hosts().pair(fixture.code())).is_err();

	assert_eq!(
		(
			unanswered,
			held_off_while_allocating.try_recv(),
			held_off_while_taking_back.try_recv()
		),
		(true, Ok(Some(true)), Ok(Some(true)))
	);
}

#[test]
fn a_code_checked_on_another_stack_is_refused_before_the_prompt() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let other = test_support::test_stack_read_through(&test_support::test_stack_pointer(None));
	let code =
		PairingCode::from_deeplink(&test_support::pairing_deeplink_on(other.clone())).unwrap();
	code.require_stack(&other).unwrap();

	let result = futures::executor::block_on(fixture.hosts().pair(code));

	assert_eq!(
		(
			result,
			fixture.platform.pair_host_reviews.lock().unwrap().clone(),
			fixture.slot_calls(),
			fixture.platform.submitted_statements().len(),
			fixture.paired(),
		),
		(
			Err(PairHostError::StackRefused {
				refusal: test_support::test_stack_refusal(fixture.hosts().services.stack().pointer().unwrap()),
			}),
			Vec::new(),
			Vec::new(),
			0,
			Vec::new(),
		)
	);
}

/// Declining is the user's whole answer: the host that showed the code must
/// learn nothing, and nothing is held for it.
#[test]
fn a_declined_host_hears_nothing() {
	let fixture = Fixture::new(StubPlatform { pair_host_declined: true, ..Default::default() }, None);

	assert_eq!(
		(fixture.pair(), fixture.handshake_answers(), fixture.slot_calls(), fixture.paired()),
		(Ok(PairHostOutcome::Declined), Vec::new(), Vec::new(), Vec::new())
	);
}

#[test]
fn rescanning_a_code_answers_again_without_resetting_the_record_or_sync() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let hosts = fixture.hosts();
	let mut changes = hosts.observe();

	futures::executor::block_on(async {
		let host = fixture.store_synced_host(fixture.peer).await;
		let id = host.pairing_id;
		let checkpoint = hosts.device_sync_checkpoint(id).await.unwrap();
		let again = hosts.pair(fixture.code()).await;

		assert_eq!(
			(
				again,
				fixture.handshake_answers(),
				hosts.list().await.unwrap(),
				hosts.device_sync_checkpoint(id).await,
				fixture.slot_calls(),
				changes.next().now_or_never(),
			),
			(
				Ok(PairHostOutcome::AlreadyPaired { host: host.clone() }),
				vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired],
				vec![host],
				Ok(checkpoint),
				vec![SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 }],
				None,
			)
		);
	});
}

/// A host that shows a code with a new encryption key cannot read what is
/// sealed to the old one, so the session of its old keys is dead. It is a new
/// host that takes the place of the one on its statement account: the old one
/// leaves the list without a second slot being held, and only the new keys
/// are served.
#[test]
fn a_host_that_pairs_under_a_new_key_takes_the_place_of_the_old_one() {
	let fixture = Fixture::accepting(&["new", "new", "new", "new"]);
	let rekeyed = PairedSsoPeer {
		encryption_public_key: OTHER_PEER.encryption_public_key,
		..fixture.peer
	};
	let mut changes = fixture.hosts().observe();
	let (events, mut serving) = mpsc::unbounded();

	let (first, outcome, served) = while_serving(&fixture, reporting_server(events, None), async {
		let first = fixture.hosts().pair(fixture.code()).await;
		let started = serving.next().await;
		let code = PairingCode::from_deeplink(&test_support::pairing_deeplink(rekeyed)).unwrap();
		let outcome = fixture.hosts().pair(code).await;
		(first, outcome, [started, serving.next().await, serving.next().await])
	});

	let (Ok(PairHostOutcome::Paired { host: first }), Ok(PairHostOutcome::Paired { host })) =
		(first, outcome)
	else {
		panic!("both codes pair a new host")
	};
	assert_eq!(
		(
			host.peer,
			futures::executor::block_on(fixture.hosts().list()).unwrap(),
			fixture.slot_calls(),
			served,
			core::iter::from_fn(|| changes.next().now_or_never().flatten()).collect::<Vec<_>>(),
		),
		(
			rekeyed,
			vec![host.clone()],
			vec![
				SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 },
				SlotCall::Allocate { peer: rekeyed, statements_submitted: 3 },
			],
			[
				Some(Serving::Started(fixture.peer)),
				Some(Serving::Stopped(fixture.peer)),
				Some(Serving::Started(rekeyed)),
			],
			vec![
				PairedHostChange::Added(first),
				PairedHostChange::Removed {
					peer: fixture.peer,
					removal: PairedHostRemoval::UnpairedHere,
				},
				PairedHostChange::Added(host),
			],
		)
	);
}

/// The pairing host waits on its code screen with no deadline of its own, so
/// a wallet out of slots has to tell it. The wallet shows its device limit for
/// this error and keeps no record of the host.
#[test]
fn a_wallet_out_of_slots_tells_the_pairing_host() {
	let fixture = Fixture::new(
		StubPlatform {
			rpc_method_responses: test_support::statement_submissions(&["new", "new"]),
			..Default::default()
		},
		Some(PairedHostSlotError::NoFreeSlot),
	);

	assert_eq!(
		(fixture.pair(), fixture.handshake_answers(), fixture.paired()),
		(
			Err(PairHostError::NoFreeSlot),
			vec![
				HandshakeOutcome::Pending,
				HandshakeOutcome::Failed(NO_FREE_SLOT_NOTICE.to_string())
			],
			Vec::new(),
		)
	);
}

/// A host that never got its answer is not paired. Keeping its record would
/// list a device that cannot connect, and keeping its slot would hold an
/// allowance nobody uses.
#[test]
fn a_host_whose_answer_never_landed_leaves_nothing_behind() {
	// Neither "new" nor "known", so the answer is rejected.
	let fixture = Fixture::accepting(&["new", "ignored", "new"]);
	let mut changes = fixture.hosts().observe();

	let outcome = fixture.pair();

	assert_eq!(
		(
			outcome,
			fixture.handshake_answers(),
			fixture.paired(),
			fixture.slot_calls(),
			changes.next().now_or_never(),
		),
		(
			Err(PairHostError::Unanswered { reason: ANSWER_NOT_ACCEPTED.to_string() }),
			vec![
				HandshakeOutcome::Pending,
				HandshakeOutcome::Paired,
				HandshakeOutcome::Failed(PAIRING_FAILED_NOTICE.to_string()),
			],
			Vec::new(),
			vec![
				SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 },
				SlotCall::Release(fixture.peer),
			],
			None,
		)
	);
}

/// Pairing again must not cost a host the pairing it already has: its session
/// keys are the same, so the session it holds still works when the new answer
/// is lost.
#[test]
fn a_lost_answer_keeps_a_host_that_was_already_paired() {
	let fixture = Fixture::accepting(&["new", "new", "new", "ignored", "new"]);
	fixture.pair().expect("the host pairs");

	let again = fixture.pair();

	assert_eq!(
		(again, fixture.paired(), fixture.slot_calls()),
		(
			Err(PairHostError::Unanswered { reason: ANSWER_NOT_ACCEPTED.to_string() }),
			vec![fixture.peer],
			vec![
				SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 },
				SlotCall::Allocate { peer: fixture.peer, statements_submitted: 3 },
			],
		)
	);
}

/// A host may activate another wallet to find a free slot. The paired host
/// then belongs to that wallet, which is the one that answers it.
#[test]
fn a_host_is_stored_for_the_wallet_its_slot_was_found_under() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let signing_host = fixture.signing_host.clone();
	*fixture.slots.during_allocation.lock().unwrap() = Some(
		async move {
			signing_host
				.activate_local_session(RootEntropy::new(OTHER_ENTROPY))
				.await
				.expect("another wallet activates");
		}
		.boxed(),
	);

	fixture.pair().expect("the host pairs");
	let under_the_other_wallet = fixture.paired();
	futures::executor::block_on(
		fixture.signing_host.activate_local_session(RootEntropy::new(ENTROPY)),
	)
	.expect("the first wallet activates");

	assert_eq!((under_the_other_wallet, fixture.paired()), (vec![fixture.peer], Vec::new()));
}

#[test]
fn a_wallet_activated_after_slot_allocation_cannot_inherit_the_pairing() {
	let fixture = Fixture::accepting(&["new"]);
	let hosts = fixture.hosts();
	let (allocated, allocated_slot) = oneshot::channel();
	*fixture.slots.during_allocation.lock().unwrap() =
		Some(async move { allocated.send(()).unwrap() }.boxed());
	let result = test_support::finish(SCRIPT_LIMIT, async {
		let reader = hosts.answering.read().await;
		let db = hosts.services.core_db().unwrap();
		let session = hosts.wallet.current_session().unwrap();
		let code = fixture.code();
		let pairing = hosts.allocate_and_answer(&db, fixture.slots.as_ref(), &session, &code);
		let switch = async {
			allocated_slot.await.unwrap();
			fixture.signing_host.activate_local_session(RootEntropy::new(OTHER_ENTROPY)).await.unwrap();
			drop(reader);
		};
		futures::join!(pairing, switch).0
	});

	assert_eq!(
		(result, fixture.paired(), fixture.handshake_answers(), fixture.slot_calls().last()),
		(Err(PairHostError::NoActiveWallet), Vec::new(), Vec::new(), Some(&SlotCall::Release(fixture.peer)))
	);
}

#[test]
fn reactivating_the_wallet_cannot_retract_an_accepted_answer() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	let accept = fixture.hold_answer();
	let outcome = test_support::finish(SCRIPT_LIMIT, async {
		let mut pairing = core::pin::pin!(fixture.hosts().pair(fixture.code()));
		assert!(
			futures::poll!(&mut pairing).is_pending(),
			"pairing must wait for the statement store's reply"
		);
		test_support::wait_until(
			|| recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD) == 2,
			"the wallet must have submitted its signed answer",
		);
		fixture.signing_host.activate_local_session(RootEntropy::new(ENTROPY)).await.unwrap();
		accept.send(()).unwrap();
		pairing.await
	});

	std::assert_matches!(outcome, Ok(PairHostOutcome::Paired { .. }));
	assert_eq!(
		(fixture.paired(), fixture.handshake_answers()),
		(vec![fixture.peer], vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired])
	);
}

#[test]
fn losing_the_wallet_during_allocation_releases_only_a_new_slot() {
	let peer = test_support::paired_peer();
	let allocate = SlotCall::Allocate { peer, statements_submitted: 1 };
	for (already_paired, expected) in [
		(false, vec![allocate.clone(), SlotCall::Release(peer)]),
		(true, vec![allocate]),
	] {
		let fixture = Fixture::accepting(&["new", "new"]);
		if already_paired {
			futures::executor::block_on(fixture.store_host(ENTROPY, peer, 10));
		}
		let signing_host = fixture.signing_host.clone();
		*fixture.slots.during_allocation.lock().unwrap() =
			Some(async move { signing_host.host_session().disconnect().await }.boxed());

		assert_eq!(
			(fixture.pair(), fixture.slot_calls()),
			(Err(PairHostError::NoActiveWallet), expected)
		);
	}
}

/// The user removed the device, so it is gone here whether or not it could
/// be reached. The result says it was not told.
#[test]
fn a_host_that_cannot_be_told_is_still_unpaired() {
	let fixture = Fixture::accepting(&["new", "new", "ignored"]);
	fixture.pair().expect("the host pairs");

	let unpaired = fixture.unpair(fixture.peer);

	assert_eq!(
		(unpaired, fixture.paired(), fixture.slot_calls().last()),
		(Ok(Unpaired::Unnotified), Vec::new(), Some(&SlotCall::Release(fixture.peer)))
	);
}

/// A host is its two keys. A notice sealed to a key the paired host never
/// showed is one it cannot read, so it would be removed without being told.
#[test]
fn a_host_is_unpaired_only_by_both_of_its_keys() {
	let fixture = Fixture::accepting(&["new", "new"]);
	fixture.pair().expect("the host pairs");
	let under_another_key = PairedSsoPeer { encryption_public_key: OTHER_PEER.encryption_public_key, ..fixture.peer };

	assert_eq!(
		(
			fixture.unpair(under_another_key),
			recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD),
			fixture.paired(),
		),
		(Err(UnpairHostError::NotPaired), 2, vec![fixture.peer])
	);
}

/// Another wallet's devices are not this wallet's to list or to remove.
#[test]
fn a_wallet_sees_only_its_own_hosts() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, OTHER_PEER, 10));

	assert_eq!(
		(
			fixture.paired(),
			fixture.unpair(OTHER_PEER),
			fixture.platform.submitted_statements().len(),
			fixture.slot_calls(),
		),
		(Vec::new(), Err(UnpairHostError::NotPaired), 0, Vec::new())
	);
}

/// A mobile dispatcher can resume a waiting call on the thread releasing its lock.
#[test]
fn mobile_list_and_unpair_calls_can_resume_inline() {
	use std::{task::{Context, Wake, Waker}, thread};

	struct Observer(Mutex<BoxFuture<'static, ()>>);

	impl Wake for Observer {
		fn wake(self: Arc<Self>) {
			let waker = Waker::from(self.clone());
			let _ = self.0.lock().unwrap().as_mut().poll(&mut Context::from_waker(&waker));
		}
	}

	let (listed, list_result) = oneshot::channel();
	let (removed, removal_result) = oneshot::channel();
	let worker = thread::spawn(move || {
		let wait = |call| Arc::new(Observer(Mutex::new(call))).wake();
		let fixture = Fixture::accepting(&[]);
		let answering = futures::executor::block_on(fixture.hosts().answering.write());
		let hosts = fixture.hosts().clone();
		wait(async move { listed.send(hosts.list().await.unwrap()).unwrap() }.fuse().boxed());
		drop(answering);

		let peer = fixture.peer;
		let hosts = fixture.hosts().clone();
		let slot = futures::executor::block_on(hosts.slot_locks.lock(peer.statement_account_id));
		wait(async move { removed.send(hosts.unpair(peer).await).unwrap() }.fuse().boxed());
		drop(slot);
	});
	let results = test_support::finish(SCRIPT_LIMIT, async {
		(list_result.await.unwrap(), removal_result.await.unwrap())
	});
	assert_eq!(results, (Vec::new(), Err(UnpairHostError::NotPaired)));
	worker.join().unwrap();
}

/// What a fake server did for one paired host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Serving {
	Started(PairedSsoPeer),
	Stopped(PairedSsoPeer),
}

struct ReportsStop {
	events: mpsc::UnboundedSender<Serving>,
	peer: PairedSsoPeer,
}

impl Drop for ReportsStop {
	fn drop(&mut self) {
		let _ = self.events.unbounded_send(Serving::Stopped(self.peer));
	}
}

/// A server for one paired host that reports to `events` when it starts and
/// when it stops, and ends with `exit`, or never when there is none.
fn reporting_server(
	events: mpsc::UnboundedSender<Serving>,
	exit: Option<ServingEnd>,
) -> impl Fn(PairedSsoPeer) -> BoxFuture<'static, ServingEnd> {
	move |peer| {
		let events = events.clone();
		async move {
			let _ = events.unbounded_send(Serving::Started(peer));
			let _reports_stop = ReportsStop { events, peer };
			match exit {
				Some(end) => end,
				None => futures::future::pending().await,
			}
		}
		.boxed()
	}
}

/// How long a script may wait for the servers it follows. A server that never
/// starts or stops then fails its test instead of hanging it.
const SCRIPT_LIMIT: Duration = Duration::from_secs(10);

/// Runs `script` while `fixture` serves its paired hosts through `serve_host`.
fn while_serving<Output>(
	fixture: &Fixture,
	serve_host: impl Fn(PairedSsoPeer) -> BoxFuture<'static, ServingEnd>,
	script: impl Future<Output = Output>,
) -> Output {
	test_support::finish(SCRIPT_LIMIT, async {
		let serving = core::pin::pin!(fixture.hosts().serve_with(|_, peer| serve_host(peer)));
		let script = core::pin::pin!(script);
		match futures::future::select(serving, script).await {
			Either::Left((Err(stopped), _)) => panic!("serving stopped: {stopped}"),
			Either::Right((output, _)) => output,
		}
	})
}

#[test]
fn unpairing_notifies_the_host_stops_serving_and_frees_the_slot() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	let peer = fixture.peer;
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		fixture.hosts().pair(fixture.code()).await.unwrap();
		let started = serving.next().await;
		let mut changes = fixture.hosts().observe();
		let result = fixture.hosts().unpair(peer).await;
		(started, result, serving.next().await, changes.next().await)
	});

	assert_eq!(
		served,
		(
			Some(Serving::Started(peer)),
			Ok(Unpaired::Notified),
			Some(Serving::Stopped(peer)),
			Some(PairedHostChange::Removed { peer, removal: PairedHostRemoval::UnpairedHere }),
		)
	);
	assert_eq!(
		(fixture.platform.submitted_statements().len(), fixture.paired(), fixture.slot_calls().last()),
		(3, Vec::new(), Some(&SlotCall::Release(peer)))
	);
}

#[test]
fn the_same_keys_start_a_new_session_even_if_the_removal_was_not_observed() {
	let fixture = Fixture::accepting(&[]);
	let peer = fixture.peer;
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		fixture.store_host(ENTROPY, peer, 10).await;
		let started = serving.next().await;
		fixture.store_host(ENTROPY, peer, 10).await;
		[started, serving.next().await, serving.next().await]
	});

	assert_eq!(
		served,
		[Some(Serving::Started(peer)), Some(Serving::Stopped(peer)), Some(Serving::Started(peer))]
	);
}

/// A host is stored before it is answered, so the caller that serves picks
/// it up while its answer is on the way. A host whose answer is lost is not
/// paired, and a host that is not paired must get no signatures.
#[test]
fn a_host_whose_answer_never_landed_is_not_left_served() {
	let fixture = Fixture::accepting(&["new", "ignored", "new"]);
	let send_answer = fixture.hold_answer();
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		let pairing = fixture.hosts().pair(fixture.code());
		let served = async {
			let started = serving.next().await;
			let _ = send_answer.send(());
			[started, serving.next().await]
		};
		futures::join!(pairing, served).1
	});

	assert_eq!(
		served,
		[Some(Serving::Started(fixture.peer)), Some(Serving::Stopped(fixture.peer))]
	);
}

/// Taking a slot back is the host's own work and can take as long as a call
/// to a chain. The hosts that stay paired are served while it runs.
#[test]
fn a_slot_taken_back_slowly_does_not_pause_serving() {
	let fixture = Fixture::accepting(&["new", "new"]);
	futures::executor::block_on(fixture.store_host(ENTROPY, OTHER_PEER, 10));
	let (release_started, release_starts) = oneshot::channel();
	let (finish_release, release_held) = oneshot::channel::<()>();
	*fixture.slots.during_release.lock().unwrap() = Some(
		async move {
			let _ = release_started.send(());
			let _ = release_held.await;
		}
		.boxed(),
	);
	let (events, mut serving) = mpsc::unbounded();
	let reports = reporting_server(events, None);
	let serve_host = move |peer| {
		if peer == OTHER_PEER {
			futures::future::ready(ServingEnd::PeerDisconnected).boxed()
		} else {
			reports(peer)
		}
	};

	let served = while_serving(&fixture, serve_host, async {
		release_starts.await.expect("the release starts");
		fixture.hosts().pair(fixture.code()).await.expect("the host pairs");
		let started = serving.next().await;
		finish_release.send(()).expect("the release is still running");
		started
	});

	assert_eq!(served, Some(Serving::Started(fixture.peer)));
}

#[test]
fn removing_the_host_finishes_even_if_the_caller_or_server_stops() {
	for removal in [PairedHostRemoval::UnpairedHere, PairedHostRemoval::PeerDisconnected] {
		let fixture = Fixture::accepting(&["new"]);
		let peer = fixture.peer;
		futures::executor::block_on(fixture.store_host(ENTROPY, peer, 10));
		let (finish, held) = oneshot::channel::<()>();
		let (released, done) = oneshot::channel();
		*fixture.slots.during_release.lock().unwrap() = Some(async move {
			held.await.unwrap();
			released.send(()).unwrap();
		}.boxed());
		let mut changes = fixture.hosts().observe();

		let removed = match removal {
			PairedHostRemoval::UnpairedHere => {
				let (answer, hold) = oneshot::channel();
				let gate = &fixture.platform.rpc_method_responses_gate;
				*gate.lock().unwrap() = Some(hold);
				let mut unpair = Box::pin(fixture.hosts().unpair(peer));
				test_support::wait_until(
					|| {
						assert!(unpair.as_mut().now_or_never().is_none(), "the notice is still pending");
						gate.lock().unwrap().is_none()
					},
					"the wallet must have submitted the disconnect",
				);
				drop(unpair);
				let _ = answer.send(());
				test_support::next(&mut changes)
			},
			PairedHostRemoval::PeerDisconnected => {
				let disconnects = |_| future::ready(ServingEnd::PeerDisconnected).boxed();
				while_serving(&fixture, disconnects, changes.next())
			},
		};
		finish.send(()).expect("the release must outlive the caller");
		test_support::finish(SCRIPT_LIMIT, done).unwrap();

		assert_eq!(
			(removed, fixture.paired(), fixture.slot_calls()),
			(Some(PairedHostChange::Removed { peer, removal }), Vec::new(), vec![SlotCall::Release(peer)])
		);
	}
}

/// A session that cannot be served under this wallet says nothing about what
/// the paired host wants, so the pairing stays. Serving it again would fail
/// the same way, so it waits for the wallet to change.
#[test]
fn a_host_that_cannot_be_served_stays_paired_and_is_not_retried() {
	let fixture = Fixture::accepting(&[]);
	let unservable = PairedSsoPeer { statement_account_id: [0x11; 32], ..OTHER_PEER };
	futures::executor::block_on(fixture.store_host(ENTROPY, unservable, 10));
	let (events, serving) = mpsc::unbounded();

	let cannot_serve = reporting_server(events, Some(ServingEnd::CannotServe));
	let served = while_serving(&fixture, cannot_serve, async {
		let mut serving = serving;
		let first = [serving.next().await, serving.next().await];
		// The next host starts after every host that was due, so a retry of
		// the first would be reported before it.
		fixture.store_host(ENTROPY, OTHER_PEER, 20).await;
		(first, serving.next().await)
	});

	assert_eq!(
		(served, fixture.paired()),
		(
			(
				[Some(Serving::Started(unservable)), Some(Serving::Stopped(unservable))],
				Some(Serving::Started(OTHER_PEER)),
			),
			vec![unservable, OTHER_PEER],
		)
	);
}

/// A session whose keys cannot be agreed on fails the same way on every
/// attempt, so serving it ends instead of trying again forever. It must not
/// end like a host that disconnected, which would forget the pairing.
#[test]
fn a_session_that_cannot_be_derived_ends_serving_without_a_disconnect() {
	let fixture = Fixture::accepting(&[]);
	let no_shared_secret = PairedSsoPeer { encryption_public_key: [0; 32], ..OTHER_PEER };

	let session = fixture.hosts().wallet.current_session().unwrap();
	let ended =
		test_support::finish(SCRIPT_LIMIT, fixture.hosts().serve_host(session, no_shared_secret));

	assert_eq!(ended, ServingEnd::CannotServe);
}

/// A session is served with the keys of the wallet that was active when it
/// started. A host paired with both wallets must get a new session after a
/// wallet change, or the old wallet keeps answering it.
#[test]
fn a_wallet_change_serves_its_hosts_again_under_the_new_wallet() {
	let fixture = Fixture::accepting(&[]);
	let shared = PairedSsoPeer { statement_account_id: [0x11; 32], ..OTHER_PEER };
	futures::executor::block_on(fixture.store_host(ENTROPY, shared, 10));
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, shared, 10));
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, OTHER_PEER, 20));
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		let before = serving.next().await;
		fixture
			.signing_host
			.activate_local_session(RootEntropy::new(OTHER_ENTROPY))
			.await
			.expect("another wallet activates");
		// The new wallet's second host starts last, so everything the change
		// did to the shared host is reported before it.
		let after = serving
			.by_ref()
			.take_while(|event| futures::future::ready(*event != Serving::Started(OTHER_PEER)))
			.collect::<Vec<_>>()
			.await;
		(before, after)
	});

	assert_eq!(
		served,
		(Some(Serving::Started(shared)), vec![Serving::Stopped(shared), Serving::Started(shared)])
	);
}

#[test]
fn a_new_caller_can_serve_only_after_the_first_stops() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(ENTROPY, OTHER_PEER, 10));
	let (events, mut serving) = mpsc::unbounded();

	let second = while_serving(&fixture, reporting_server(events, None), async {
		serving.next().await;
		fixture.hosts().serve().await
	});
	std::assert_matches!(second, Err(ServePairedHostsError::AlreadyServing));

	let (events, mut serving) = mpsc::unbounded();
	let resumed = while_serving(&fixture, reporting_server(events, None), serving.next());
	assert_eq!(resumed, Some(Serving::Started(OTHER_PEER)));
}

#[test]
fn a_queued_approval_cannot_pair_another_wallet() {
	let fixture = Fixture::accepting(&[]);
	let outcome = test_support::finish(SCRIPT_LIMIT, async {
		let queue = fixture.hosts().pairing.lock().await;
		let mut pairing = core::pin::pin!(fixture.hosts().pair(fixture.code()));
		assert!(futures::poll!(&mut pairing).is_pending(), "the approved code must wait its turn");
		assert_eq!(fixture.platform.pair_host_reviews.lock().unwrap().len(), 1);
		fixture
			.signing_host
			.activate_local_session(RootEntropy::new(OTHER_ENTROPY))
			.await
			.unwrap();
		drop(queue);
		pairing.await
	});
	assert_eq!(
		(outcome, fixture.slot_calls(), fixture.paired()),
		(Err(PairHostError::NoActiveWallet), Vec::new(), Vec::new())
	);
}

#[test]
fn an_unanswered_replacement_keeps_the_original_host_and_its_slot() {
	let fixture = Fixture::accepting(&["new", "ignored", "new"]);
	let previous = PairedSsoPeer { encryption_public_key: OTHER_PEER.encryption_public_key, ..fixture.peer };
	let hosts = fixture.hosts();
	let original = futures::executor::block_on(fixture.store_synced_host(previous));
	let mut changes = hosts.observe();

	let send_answer = fixture.hold_answer();
	let (events, serving) = mpsc::unbounded();
	let (outcome, listed) = while_serving(&fixture, reporting_server(events, None), async {
		let reconnect = async {
			let replacement = Serving::Started(fixture.peer);
			assert!(
				serving.any(|event| future::ready(event == replacement)).await,
				"the app must reconnect while the replacement can still fail"
			);
			futures::join!(hosts.list(), async { send_answer.send(()).unwrap() }).0.unwrap()
		};
		futures::join!(hosts.pair(fixture.code()), reconnect)
	});

	assert_eq!(
		(
			outcome,
			listed,
			futures::executor::block_on(hosts.device_sync_checkpoint(original.pairing_id)),
			fixture.slot_calls(),
			changes.next().now_or_never()
		),
		(
			Err(PairHostError::Unanswered { reason: ANSWER_NOT_ACCEPTED.to_string() }),
			vec![original],
			Ok(DeviceSyncCheckpoint {
				outgoing_update_time: Some(42),
				last_sync_offer_id: Some("original".to_string()),
			}),
			vec![SlotCall::Allocate { peer: fixture.peer, statements_submitted: 1 }],
			None,
		)
	);
}

#[test]
fn a_disconnect_cannot_be_signed_by_the_next_wallet() {
	let fixture = Fixture::accepting(&["new"]);
	let peer = fixture.peer;
	let result = test_support::finish(SCRIPT_LIMIT, async {
		fixture.store_host(ENTROPY, peer, 10).await;
		let slot = fixture.hosts().slot_locks.lock(peer.statement_account_id).await;
		let mut unpair = core::pin::pin!(fixture.hosts().unpair(peer));
		assert!(
			futures::poll!(&mut unpair).is_pending(),
			"unpair must wait for the pending allocation"
		);
		fixture
			.signing_host
			.activate_local_session(RootEntropy::new(OTHER_ENTROPY))
			.await
			.unwrap();
		drop(slot);
		unpair.await
	});

	let sent = recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD);
	assert_eq!((result, sent), (Ok(Unpaired::Unnotified), 0));
}

#[test]
fn a_fresh_activation_of_the_same_wallet_needs_a_fresh_responder() {
	let fixture = Fixture::accepting(&[]);
	let peer = OTHER_PEER;
	futures::executor::block_on(fixture.store_host(ENTROPY, peer, 10));
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		let started = serving.next().await;
		fixture
			.signing_host
			.activate_local_session(RootEntropy::new(ENTROPY))
			.await
			.unwrap();
		[started, serving.next().await, serving.next().await]
	});

	assert_eq!(
		served,
		[Some(Serving::Started(peer)), Some(Serving::Stopped(peer)), Some(Serving::Started(peer))]
	);
}

#[test]
fn a_disconnect_waiting_for_its_slot_does_not_block_another_host() {
	let fixture = Fixture::accepting(&[]);
	let peer = OTHER_PEER;
	futures::executor::block_on(fixture.store_host(ENTROPY, peer, 10));
	let slot =
		futures::executor::block_on(fixture.hosts().slot_locks.lock(peer.statement_account_id));
	let (events, mut serving) = mpsc::unbounded();
	let report = reporting_server(events, Some(ServingEnd::PeerDisconnected));
	let started = while_serving(&fixture, report, async {
		assert_eq!(serving.next().await, Some(Serving::Started(peer)));
		assert_eq!(serving.next().await, Some(Serving::Stopped(peer)));
		fixture.store_host(ENTROPY, fixture.peer, 20).await;
		let started = serving.next().await;
		drop(slot);
		started
	});
	assert_eq!(started, Some(Serving::Started(fixture.peer)));
}
