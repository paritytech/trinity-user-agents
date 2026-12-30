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
		sso::pairing::{self, PairingDeviceIdentity, VersionedHandshakeProposal, latest, v3},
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
	/// The host that shows the pairing code, with the secret its answers are
	/// read with.
	pairing_host: PairingDeviceIdentity,
}

impl Fixture {
	/// A fixture over `platform` whose slots refuse with `refusal`.
	fn new(platform: StubPlatform, refusal: Option<PairedHostSlotError>) -> Self {
		let platform = Arc::new(platform);
		let signing_host = runtime_tests::active_signing_host(platform.clone());
		Self::with_host(platform, signing_host, refusal)
	}

	fn with_host(
		platform: Arc<StubPlatform>,
		signing_host: Arc<SigningHost>,
		refusal: Option<PairedHostSlotError>,
	) -> Self {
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
		Self {
			platform,
			signing_host,
			slots,
			pairing_host: pairing::generate_pairing_device_identity().unwrap(),
		}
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

	fn peer(&self) -> PairedSsoPeer {
		PairedSsoPeer {
			statement_account_id: self.pairing_host.statement_store_public_key,
			encryption_public_key: self.pairing_host.encryption_public_key,
		}
	}

	/// The pairing code the pairing host shows, in handshake V3.
	fn code(&self) -> PairingCode {
		Self::code_of(self.peer())
	}

	/// The pairing code a host with the keys of `peer` shows, in handshake V3.
	fn code_of(peer: PairedSsoPeer) -> PairingCode {
		let code = VersionedHandshakeProposal::V3(v3::HandshakeProposal {
			device: peer,
			metadata: v3::Metadata(vec![v3::MetadataEntry {
				key: v3::MetadataKey::HostName,
				value: "Polkadot Web".to_string(),
			}]),
		});
		test_support::pairing_code(code)
	}

	fn metadata() -> PairingProposalMetadata {
		PairingProposalMetadata {
			host_name: Some("Polkadot Web".to_string()),
			..PairingProposalMetadata::default()
		}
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
					.decrypt(self.pairing_host.encryption_secret_key)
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
			..PairingProposalMetadata::default()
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

fn other_peer() -> PairedSsoPeer {
	PairedSsoPeer { statement_account_id: [0x51; 32], encryption_public_key: [0x62; 32] }
}

/// The pairing host leaves its code screen on the first notice and needs its
/// slot before it gets the answer, since the answer is what makes it start
/// posting requests. A host is listed and announced only once that answer
/// landed.
#[test]
fn an_approved_host_gets_its_slot_before_its_answer() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let mut changes = fixture.hosts().observe();

	let outcome = fixture.pair().expect("the host pairs");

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
			fixture.peer(),
			Fixture::metadata(),
			vec![PairHostReview { peer: fixture.peer(), metadata: Fixture::metadata() }],
			vec![SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 }],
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
			Some(fixture.peer()),
			vec![fixture.peer()],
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
fn a_pairing_host_on_the_same_stack_is_answered() {
	let platform = Arc::new(StubPlatform {
		rpc_method_responses: test_support::statement_submissions(&["new", "new"]),
		..Default::default()
	});
	let stack = test_support::signed_test_stack();
	let services = runtime_tests::services_on_stack(
		platform.clone(),
		stack.clone(),
		crate::latest::HostPlatform::Ios,
	);
	let fixture =
		Fixture::with_host(platform, runtime_tests::active_signing_host_with(services), None);
	let deeplink = test_support::pairing_deeplink_with(fixture.peer(), stack.clone());
	let code = PairingCode::from_deeplink(&deeplink).unwrap();

	let outcome = futures::executor::block_on(fixture.hosts().pair(code)).unwrap();
	let PairHostOutcome::Paired { host } = outcome else {
		panic!("expected a new pairing, got {outcome:?}")
	};
	assert_eq!(
		(host.metadata.stack, fixture.paired(), fixture.handshake_answers()),
		(
			Some(stack.id().to_owned()),
			vec![fixture.peer()],
			vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired],
		)
	);
}

#[test]
fn a_code_checked_on_another_stack_is_refused_before_the_prompt() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let other = test_support::signed_test_stack();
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
			Err(PairHostError::StackRefused { refusal: PairingStackRefusal::NoLink }),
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

/// A host whose first answer was lost shows its code again. It gets a fresh
/// answer, and the wallet neither lists it twice nor forgets when it first
/// paired.
#[test]
fn pairing_again_answers_again_and_keeps_the_first_record() {
	let fixture = Fixture::accepting(&["new", "new"]);
	let host = futures::executor::block_on(fixture.store_host(ENTROPY, fixture.peer(), 10));
	let mut changes = fixture.hosts().observe();

	let again = fixture.pair();

	assert_eq!(
		(
			again,
			fixture.handshake_answers(),
			futures::executor::block_on(fixture.hosts().list()).unwrap(),
			fixture.slot_calls(),
			changes.next().now_or_never(),
		),
		(
			Ok(PairHostOutcome::AlreadyPaired { host: host.clone() }),
			vec![HandshakeOutcome::Pending, HandshakeOutcome::Paired],
			vec![host],
			vec![SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 }],
			None,
		)
	);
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
		encryption_public_key: pairing::generate_pairing_device_identity()
			.unwrap()
			.encryption_public_key,
		..fixture.peer()
	};
	let mut changes = fixture.hosts().observe();
	let (events, mut serving) = mpsc::unbounded();

	let (first, outcome, served) = while_serving(&fixture, reporting_server(events, None), async {
		let first = fixture.hosts().pair(fixture.code()).await;
		let started = serving.next().await;
		let outcome = fixture.hosts().pair(Fixture::code_of(rekeyed)).await;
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
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 },
				SlotCall::Allocate { peer: rekeyed, statements_submitted: 3 },
			],
			[
				Some(Serving::Started(fixture.peer())),
				Some(Serving::Stopped(fixture.peer())),
				Some(Serving::Started(rekeyed)),
			],
			vec![
				PairedHostChange::Added(first),
				PairedHostChange::Removed {
					peer: fixture.peer(),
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
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 },
				SlotCall::Release(fixture.peer()),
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
			vec![fixture.peer()],
			vec![
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 },
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 3 },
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

	assert_eq!((under_the_other_wallet, fixture.paired()), (vec![fixture.peer()], Vec::new()));
}

/// Signs the wallet out while the next slot is allocated, so the pairing
/// finds no wallet to be stored for.
fn sign_out_during_allocation(fixture: &Fixture) {
	let signing_host = fixture.signing_host.clone();
	*fixture.slots.during_allocation.lock().unwrap() =
		Some(async move { signing_host.host_session().disconnect().await }.boxed());
}

/// A slot that no listed host holds cannot be freed by the user, so a pairing
/// that cannot be stored gives its slot back.
#[test]
fn a_pairing_that_cannot_be_stored_gives_its_slot_back() {
	let fixture = Fixture::accepting(&["new", "new"]);
	sign_out_during_allocation(&fixture);

	assert_eq!(
		(fixture.pair(), fixture.slot_calls()),
		(
			Err(PairHostError::NoActiveWallet),
			vec![
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 },
				SlotCall::Release(fixture.peer()),
			],
		)
	);
}

/// A host that is already paired posts its requests under its slot, so a
/// second pairing that cannot be stored must leave that slot alone.
#[test]
fn a_pairing_that_cannot_be_stored_leaves_a_paired_host_its_slot() {
	let fixture = Fixture::accepting(&["new", "new"]);
	futures::executor::block_on(fixture.store_host(ENTROPY, fixture.peer(), 10));
	sign_out_during_allocation(&fixture);

	assert_eq!(
		(fixture.pair(), fixture.slot_calls()),
		(
			Err(PairHostError::NoActiveWallet),
			vec![SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 }],
		)
	);
}

/// Unpairing is complete only when the host is told, no longer listed and its
/// slot is free for the next device.
#[test]
fn an_unpaired_host_is_told_and_its_slot_freed() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	fixture.pair().expect("the host pairs");
	let mut changes = fixture.hosts().observe();

	let unpaired = fixture.unpair(fixture.peer());

	assert_eq!(
		(
			unpaired,
			recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD),
			fixture.paired(),
			fixture.slot_calls().last(),
			changes.next().now_or_never(),
		),
		(
			Ok(Unpaired::Notified),
			3,
			Vec::new(),
			Some(&SlotCall::Release(fixture.peer())),
			Some(Some(PairedHostChange::Removed {
				peer: fixture.peer(),
				removal: PairedHostRemoval::UnpairedHere,
			})),
		)
	);
}

/// The user removed the device, so it is gone here whether or not it could
/// be reached. The result says it was not told.
#[test]
fn a_host_that_cannot_be_told_is_still_unpaired() {
	let fixture = Fixture::accepting(&["new", "new", "ignored"]);
	fixture.pair().expect("the host pairs");

	let unpaired = fixture.unpair(fixture.peer());

	assert_eq!(
		(unpaired, fixture.paired(), fixture.slot_calls().last()),
		(Ok(Unpaired::Unnotified), Vec::new(), Some(&SlotCall::Release(fixture.peer())))
	);
}

/// Telling a host nobody paired with that its session ended would sign a
/// statement for a stranger.
#[test]
fn a_host_that_is_not_paired_is_not_told_anything() {
	let fixture = Fixture::accepting(&[]);

	assert_eq!(
		(
			fixture.unpair(other_peer()),
			recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD),
			fixture.slot_calls(),
		),
		(Err(UnpairHostError::NotPaired), 0, Vec::new())
	);
}

/// A host is its two keys. A notice sealed to a key the paired host never
/// showed is one it cannot read, so it would be removed without being told.
#[test]
fn a_host_is_unpaired_only_by_both_of_its_keys() {
	let fixture = Fixture::accepting(&["new", "new"]);
	fixture.pair().expect("the host pairs");
	let under_another_key = PairedSsoPeer { encryption_public_key: [0x62; 32], ..fixture.peer() };

	assert_eq!(
		(
			fixture.unpair(under_another_key),
			recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD),
			fixture.paired(),
		),
		(Err(UnpairHostError::NotPaired), 2, vec![fixture.peer()])
	);
}

/// Another wallet's devices are not this wallet's to list or to remove.
#[test]
fn a_wallet_sees_only_its_own_hosts() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, other_peer(), 10));

	assert_eq!(
		(fixture.paired(), fixture.unpair(other_peer())),
		(Vec::new(), Err(UnpairHostError::NotPaired))
	);
}

/// A mobile dispatcher can resume a waiting list observer inside the wake call.
#[test]
fn a_host_list_observer_can_resume_inline() {
	use std::{task::{Context, Wake, Waker}, thread};

	struct Observer(Mutex<BoxFuture<'static, ()>>);

	impl Wake for Observer {
		fn wake(self: Arc<Self>) {
			futures::executor::block_on(self.0.lock().unwrap().as_mut());
		}
	}

	let (listed, result) = oneshot::channel();
	let worker = thread::spawn(move || {
		let fixture = Fixture::accepting(&[]);
		let answering = futures::executor::block_on(fixture.hosts().answering.write());
		let hosts = fixture.hosts().clone();
		let list = async move { listed.send(hosts.list().await.unwrap()).unwrap() };
		let observer = Arc::new(Observer(Mutex::new(list.boxed())));
		let waker = Waker::from(observer.clone());
		let mut context = Context::from_waker(&waker);
		assert!(
			observer.0.lock().unwrap().as_mut().poll(&mut context).is_pending(),
			"an observer waits for the handshake to settle"
		);
		drop(answering);
	});

	assert_eq!(test_support::finish(SCRIPT_LIMIT, result).unwrap(), Vec::new());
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

/// A host answered while nobody serves it would post requests into the void,
/// and one still served after the user removed it would keep getting
/// signatures.
#[test]
fn a_host_is_served_from_its_pairing_until_it_is_unpaired() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	let (events, mut serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, None), async {
		fixture.hosts().pair(fixture.code()).await.expect("the host pairs");
		let started = serving.next().await;
		fixture.hosts().unpair(fixture.peer()).await.expect("the host unpairs");
		[started, serving.next().await]
	});

	assert_eq!(
		served,
		[Some(Serving::Started(fixture.peer())), Some(Serving::Stopped(fixture.peer()))]
	);
}

#[test]
fn the_same_keys_start_a_new_session_even_if_the_removal_was_not_observed() {
	let fixture = Fixture::accepting(&[]);
	let peer = fixture.peer();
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

/// A host that ended the session from its side is no longer a device of this
/// wallet: it leaves the list, the user's contacts can be told, and its slot
/// is free again.
#[test]
fn a_host_that_disconnects_is_forgotten() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(ENTROPY, other_peer(), 10));
	let mut changes = fixture.hosts().observe();
	let (events, _serving) = mpsc::unbounded();
	let disconnects = reporting_server(events, Some(ServingEnd::PeerDisconnected));

	let (released, release) = oneshot::channel();
	*fixture.slots.during_release.lock().unwrap() = Some(
		async move {
			let _ = released.send(());
		}
		.boxed(),
	);

	let removed = while_serving(&fixture, disconnects, async {
		let removed = changes.next().await;
		release.await.expect("the host's slot is released");
		removed
	});

	assert_eq!(
		(removed, fixture.paired(), fixture.slot_calls()),
		(
			Some(PairedHostChange::Removed {
				peer: other_peer(),
				removal: PairedHostRemoval::PeerDisconnected,
			}),
			Vec::new(),
			vec![SlotCall::Release(other_peer())],
		)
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
		[Some(Serving::Started(fixture.peer())), Some(Serving::Stopped(fixture.peer()))]
	);
}

/// Taking a slot back is the host's own work and can take as long as a call
/// to a chain. The hosts that stay paired are served while it runs.
#[test]
fn a_slot_taken_back_slowly_does_not_pause_serving() {
	let fixture = Fixture::accepting(&["new", "new"]);
	futures::executor::block_on(fixture.store_host(ENTROPY, other_peer(), 10));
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
		if peer == other_peer() {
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

	assert_eq!(served, Some(Serving::Started(fixture.peer())));
}

/// A host stops serving when it goes away, and may do so right after a paired
/// host disconnected. The slot of that host is still the wallet's to get
/// back, and nothing is left that would ask for it again.
#[test]
fn a_slot_is_taken_back_even_when_serving_stops_first() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(ENTROPY, other_peer(), 10));
	let (finish_release, release_held) = oneshot::channel::<()>();
	let (release_finished, release_finishes) = oneshot::channel();
	*fixture.slots.during_release.lock().unwrap() = Some(
		async move {
			let _ = release_held.await;
			let _ = release_finished.send(());
		}
		.boxed(),
	);
	let mut changes = fixture.hosts().observe();
	let (events, _serving) = mpsc::unbounded();
	let disconnects = reporting_server(events, Some(ServingEnd::PeerDisconnected));

	while_serving(&fixture, disconnects, changes.next());
	let _ = finish_release.send(());

	assert_eq!(test_support::finish(SCRIPT_LIMIT, release_finishes), Ok(()));
}

/// A session that cannot be served under this wallet says nothing about what
/// the paired host wants, so the pairing stays. Serving it again would fail
/// the same way, so it waits for the wallet to change.
#[test]
fn a_host_that_cannot_be_served_stays_paired_and_is_not_retried() {
	let fixture = Fixture::accepting(&[]);
	let unservable = PairedSsoPeer { statement_account_id: [0x11; 32], ..other_peer() };
	futures::executor::block_on(fixture.store_host(ENTROPY, unservable, 10));
	let (events, serving) = mpsc::unbounded();

	let cannot_serve = reporting_server(events, Some(ServingEnd::CannotServe));
	let served = while_serving(&fixture, cannot_serve, async {
		let mut serving = serving;
		let first = [serving.next().await, serving.next().await];
		// The next host starts after every host that was due, so a retry of
		// the first would be reported before it.
		fixture.store_host(ENTROPY, other_peer(), 20).await;
		(first, serving.next().await)
	});

	assert_eq!(
		(served, fixture.paired()),
		(
			(
				[Some(Serving::Started(unservable)), Some(Serving::Stopped(unservable))],
				Some(Serving::Started(other_peer())),
			),
			vec![unservable, other_peer()],
		)
	);
}

/// A session whose keys cannot be agreed on fails the same way on every
/// attempt, so serving it ends instead of trying again forever. It must not
/// end like a host that disconnected, which would forget the pairing.
#[test]
fn a_session_that_cannot_be_derived_ends_serving_without_a_disconnect() {
	let fixture = Fixture::accepting(&[]);
	let no_shared_secret = PairedSsoPeer { encryption_public_key: [0; 32], ..other_peer() };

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
	let shared = PairedSsoPeer { statement_account_id: [0x11; 32], ..other_peer() };
	futures::executor::block_on(fixture.store_host(ENTROPY, shared, 10));
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, shared, 10));
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, other_peer(), 20));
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
			.take_while(|event| futures::future::ready(*event != Serving::Started(other_peer())))
			.collect::<Vec<_>>()
			.await;
		(before, after)
	});

	assert_eq!(
		served,
		(Some(Serving::Started(shared)), vec![Serving::Stopped(shared), Serving::Started(shared)])
	);
}

/// Two servers would answer every request twice.
#[test]
fn the_paired_hosts_are_served_by_one_caller() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(ENTROPY, other_peer(), 10));
	let (events, mut serving) = mpsc::unbounded();

	let second = while_serving(&fixture, reporting_server(events, None), async {
		serving.next().await;
		fixture.hosts().serve().await
	});

	std::assert_matches!(second, Err(ServePairedHostsError::AlreadyServing));
}

/// A host stops serving and serves again on the same runtime, as the CLI does
/// when its serving task ended.
#[test]
fn a_caller_that_stopped_serving_can_serve_again() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(ENTROPY, other_peer(), 10));

	let served = [(), ()].map(|()| {
		let (events, mut serving) = mpsc::unbounded();
		while_serving(&fixture, reporting_server(events, None), serving.next())
	});

	assert_eq!(served, [Some(Serving::Started(other_peer())); 2]);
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
	let previous = PairedSsoPeer { encryption_public_key: [0x62; 32], ..fixture.peer() };
	let hosts = fixture.hosts();
	let original = futures::executor::block_on(fixture.store_synced_host(previous));
	let mut changes = hosts.observe();

	let send_answer = fixture.hold_answer();
	let (events, serving) = mpsc::unbounded();
	let (outcome, listed) = while_serving(&fixture, reporting_server(events, None), async {
		let reconnect = async {
			let replacement = Serving::Started(fixture.peer());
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
			vec![SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 }],
			None,
		)
	);
}

#[test]
fn a_disconnect_cannot_be_signed_by_the_next_wallet() {
	let fixture = Fixture::accepting(&["new"]);
	let peer = fixture.peer();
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
	let peer = other_peer();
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
	let peer = other_peer();
	futures::executor::block_on(fixture.store_host(ENTROPY, peer, 10));
	let slot =
		futures::executor::block_on(fixture.hosts().slot_locks.lock(peer.statement_account_id));
	let (events, mut serving) = mpsc::unbounded();
	let report = reporting_server(events, Some(ServingEnd::PeerDisconnected));
	let started = while_serving(&fixture, report, async {
		assert_eq!(serving.next().await, Some(Serving::Started(peer)));
		assert_eq!(serving.next().await, Some(Serving::Stopped(peer)));
		fixture.store_host(ENTROPY, fixture.peer(), 20).await;
		let started = serving.next().await;
		drop(slot);
		started
	});
	assert_eq!(started, Some(Serving::Started(fixture.peer())));
}
