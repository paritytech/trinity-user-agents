use futures::future::Either;
use parity_scale_codec::Encode;
use truapi::versioned::IntoLatest;

use super::*;
use crate::{
	Spawner,
	host_logic::{
		root_entropy::RootEntropy,
		sso::pairing::{
			PairingDeviceIdentity, VersionedHandshakeProposal, decode_app_handshake_data,
			decrypt_v2_handshake_response, generate_pairing_device_identity, v2, v3,
		},
		statement_store::{SUBMIT_STATEMENT_METHOD, decode_verified_statement_data},
	},
	platform::{HostInfo, Platform, PlatformInfo, SigningHostConfig},
	runtime::{LocalActivation, signing_host::SigningHost},
	store::open_memory_core_db,
	test_support::{StubPlatform, recorded_rpc_method_count},
};

const ENTROPY: [u8; 16] = [0xab; 16];
const OTHER_ENTROPY: [u8; 16] = [0xcd; 16];

/// One call the service made for a paired host's statement slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
		let config = SigningHostConfig::new(
			HostInfo {
				name: "Polkadot Mobile".to_string(),
				icon: None,
				version: None,
				platform: truapi::latest::HostPlatform::Unknown,
			},
			PlatformInfo::default(),
			crate::test_support::dot_test_stack(),
		)
		.expect("signing host config is valid");
		let services = RuntimeServices::new(
			platform.clone() as Arc<dyn Platform>,
			config.host.host_info.clone(),
			config.stack.clone(),
			Spawner::for_test(),
		);
		services.install_core_db(open_memory_core_db()).expect("the database installs once");
		let signing_host = SigningHost::new(services);
		futures::executor::block_on(signing_host.activate_local_session(RootEntropy::new(ENTROPY)))
			.expect("activation succeeds");
		let slots = Arc::new(RecordingSlots {
			calls: Mutex::new(Vec::new()),
			refusal,
			during_allocation: Mutex::new(None),
			sent_rpc: platform.sent_rpc.clone(),
		});
		assert!(signing_host.paired_hosts().install_slots(slots.clone()));
		Self {
			platform,
			signing_host,
			slots,
			pairing_host: generate_pairing_device_identity().unwrap(),
		}
	}

	/// A fixture whose statement store answers each submission in turn with
	/// the next status of `submissions`.
	fn accepting(submissions: &[&str]) -> Self {
		Self::new(StubPlatform { rpc_method_responses: submitted(submissions), ..Default::default() }, None)
	}

	fn hosts(&self) -> &PairedHosts {
		self.signing_host.paired_hosts()
	}

	fn peer(&self) -> PairedSsoPeer {
		PairedSsoPeer {
			statement_account_id: self.pairing_host.statement_store_public_key,
			encryption_public_key: self.pairing_host.encryption_public_key,
		}
	}

	/// The pairing code the pairing host shows, in handshake V3.
	fn deeplink(&self) -> String {
		let code = VersionedHandshakeProposal::V3(v3::Proposal {
			device: v2::Device {
				statement_account_id: self.pairing_host.statement_store_public_key,
				encryption_public_key: self.pairing_host.encryption_public_key,
			},
			metadata: v3::Metadata(vec![v3::MetadataEntry {
				key: v3::MetadataKey::HostName,
				value: "Polkadot Web".to_string(),
			}]),
		});
		format!("polkadotapp://pair?handshake={}", hex::encode(code.encode()))
	}

	fn metadata() -> PairingProposalMetadata {
		PairingProposalMetadata {
			host_name: Some("Polkadot Web".to_string()),
			..PairingProposalMetadata::default()
		}
	}

	fn pair(&self) -> Result<PairHostOutcome, PairHostError> {
		futures::executor::block_on(self.hosts().pair(&self.deeplink()))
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
	fn handshake_answers(&self) -> Vec<HandshakeAnswer> {
		self.platform
			.sent_rpc
			.lock()
			.unwrap()
			.iter()
			.map(|request| serde_json::from_str::<serde_json::Value>(request).unwrap())
			.filter(|request| request["method"] == SUBMIT_STATEMENT_METHOD)
			.map(|request| {
				let statement_hex = request["params"][0].as_str().unwrap();
				let statement = hex::decode(statement_hex.trim_start_matches("0x")).unwrap();
				let verified = decode_verified_statement_data(&statement, None).unwrap();
				let v2::Response { public_key, encrypted_message } =
					decode_app_handshake_data(&verified.data).unwrap().into_latest();
				let answer = decrypt_v2_handshake_response(
					self.pairing_host.encryption_secret_key,
					public_key,
					&encrypted_message,
				)
				.unwrap();
				match answer {
					v2::EncryptedResponse::Pending(_) => HandshakeAnswer::Pending,
					v2::EncryptedResponse::Success(_) => HandshakeAnswer::Paired,
					v2::EncryptedResponse::Failed(reason) => HandshakeAnswer::Failed(reason),
				}
			})
			.collect()
	}

	/// Stores a host for the wallet from `entropy` without pairing it.
	async fn store_host(
		&self,
		entropy: [u8; 16],
		peer: PairedSsoPeer,
		paired_at: u64,
	) -> PairedHost {
		let wallet = RootEntropy::new(entropy).derive_root_keypair().unwrap().public.to_bytes();
		let host = PairedHost { peer, metadata: Fixture::metadata(), paired_at };
		let stored = host.clone();
		let db = self.hosts().services.core_db().unwrap();
		db.write(move |tx| Ok(store::save(tx, &wallet, &stored)?))
			.await
			.expect("the host is stored");
		host
	}
}

/// What a pairing host reads from one handshake answer.
#[derive(Debug, PartialEq, Eq)]
enum HandshakeAnswer {
	Pending,
	Paired,
	Failed(String),
}

fn submitted(statuses: &[&str]) -> Vec<(&'static str, String)> {
	statuses
		.iter()
		.map(|status| (SUBMIT_STATEMENT_METHOD, format!(r#"{{"status":"{status}"}}"#)))
		.collect()
}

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
			vec![HandshakeAnswer::Pending, HandshakeAnswer::Paired],
			vec![host.clone()],
			Some(Some(PairedHostChange::Added(host.clone()))),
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
	let fixture = Fixture::accepting(&["new", "new", "new", "new"]);
	let mut changes = fixture.hosts().observe();
	let Ok(PairHostOutcome::Paired { host }) = fixture.pair() else {
		panic!("the host pairs")
	};

	let again = fixture.pair();

	assert_eq!(
		(
			again,
			futures::executor::block_on(fixture.hosts().list()).unwrap(),
			fixture.slot_calls(),
			[changes.next().now_or_never(), changes.next().now_or_never()],
		),
		(
			Ok(PairHostOutcome::AlreadyPaired { host: host.clone() }),
			vec![host.clone()],
			vec![
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 1 },
				SlotCall::Allocate { peer: fixture.peer(), statements_submitted: 3 },
			],
			[Some(Some(PairedHostChange::Added(host.clone()))), None],
		)
	);
}

/// The pairing host waits on its code screen with no deadline of its own, so
/// a wallet out of slots has to tell it. The wallet shows its device limit for
/// this error and keeps no record of the host.
#[test]
fn a_wallet_out_of_slots_tells_the_pairing_host() {
	let fixture = Fixture::new(
		StubPlatform { rpc_method_responses: submitted(&["new", "new"]), ..Default::default() },
		Some(PairedHostSlotError::NoFreeSlot),
	);

	assert_eq!(
		(fixture.pair(), fixture.handshake_answers(), fixture.paired()),
		(
			Err(PairHostError::NoFreeSlot),
			vec![HandshakeAnswer::Pending, HandshakeAnswer::Failed(NO_FREE_SLOT_NOTICE.to_string())],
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

	std::assert_matches!(outcome, Err(PairHostError::Unanswered { .. }));
	assert_eq!(
		(
			fixture.handshake_answers().last(),
			fixture.paired(),
			fixture.slot_calls(),
			changes.next().now_or_never(),
		),
		(
			Some(&HandshakeAnswer::Failed(PAIRING_FAILED_NOTICE.to_string())),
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

	std::assert_matches!(again, Err(PairHostError::Unanswered { .. }));
	assert_eq!(
		(fixture.paired(), fixture.slot_calls()),
		(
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

/// Unpairing is complete only when the host is told, no longer listed and its
/// slot is free for the next device.
#[test]
fn an_unpaired_host_is_told_and_its_slot_freed() {
	let fixture = Fixture::accepting(&["new", "new", "new"]);
	fixture.pair().expect("the host pairs");
	let mut changes = fixture.hosts().observe();

	let unpaired = futures::executor::block_on(fixture.hosts().unpair(fixture.peer()));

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

	let unpaired = futures::executor::block_on(fixture.hosts().unpair(fixture.peer()));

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
			futures::executor::block_on(fixture.hosts().unpair(other_peer())),
			recorded_rpc_method_count(&fixture.platform.sent_rpc, SUBMIT_STATEMENT_METHOD),
			fixture.slot_calls(),
		),
		(Err(UnpairHostError::NotPaired), 0, Vec::new())
	);
}

/// Another wallet's devices are not this wallet's to list or to remove.
#[test]
fn a_wallet_sees_only_its_own_hosts() {
	let fixture = Fixture::accepting(&[]);
	futures::executor::block_on(fixture.store_host(OTHER_ENTROPY, other_peer(), 10));

	assert_eq!(
		(fixture.paired(), futures::executor::block_on(fixture.hosts().unpair(other_peer()))),
		(Vec::new(), Err(UnpairHostError::NotPaired))
	);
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
	exit: Option<bool>,
) -> impl Fn(PairedSsoPeer) -> BoxFuture<'static, bool> {
	move |peer| {
		let events = events.clone();
		async move {
			let _ = events.unbounded_send(Serving::Started(peer));
			let _reports_stop = ReportsStop { events, peer };
			match exit {
				Some(disconnected) => disconnected,
				None => futures::future::pending().await,
			}
		}
		.boxed()
	}
}

/// Runs `script` while `fixture` serves its paired hosts through `serve_host`.
fn while_serving<Output>(
	fixture: &Fixture,
	serve_host: impl Fn(PairedSsoPeer) -> BoxFuture<'static, bool>,
	script: impl Future<Output = Output>,
) -> Output {
	futures::executor::block_on(async {
		let serving = core::pin::pin!(fixture.hosts().serve_with(serve_host));
		match futures::future::select(serving, core::pin::pin!(script)).await {
			Either::Left((stopped, _)) => panic!("serving stopped: {stopped}"),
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
		fixture.hosts().pair(&fixture.deeplink()).await.expect("the host pairs");
		let started = serving.next().await;
		fixture.hosts().unpair(fixture.peer()).await.expect("the host unpairs");
		[started, serving.next().await]
	});

	assert_eq!(
		served,
		[Some(Serving::Started(fixture.peer())), Some(Serving::Stopped(fixture.peer()))]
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

	let removed =
		while_serving(&fixture, reporting_server(events, Some(true)), changes.next());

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

/// A session that cannot be served under this wallet says nothing about what
/// the paired host wants, so the pairing stays. Serving it again would fail
/// the same way, so it waits for the wallet to change.
#[test]
fn a_host_that_cannot_be_served_stays_paired_and_is_not_retried() {
	let fixture = Fixture::accepting(&[]);
	let unservable = PairedSsoPeer { statement_account_id: [0x11; 32], ..other_peer() };
	futures::executor::block_on(fixture.store_host(ENTROPY, unservable, 10));
	let (events, serving) = mpsc::unbounded();

	let served = while_serving(&fixture, reporting_server(events, Some(false)), async {
		let mut serving = serving;
		let first = [serving.next().await, serving.next().await];
		// The next host starts after every host that was due, so a retry of
		// the first would be reported before it.
		let added = fixture.store_host(ENTROPY, other_peer(), 20).await;
		fixture.hosts().publish(PairedHostChange::Added(added));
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

	assert_eq!(second, ServePairedHostsError::AlreadyServing);
}
