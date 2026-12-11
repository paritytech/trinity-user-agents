//! A local session that starts before its username is registered gets the
//! username once the gateway registers it.

use core::time::Duration;
use std::sync::Mutex;

use futures::{
	StreamExt,
	channel::mpsc::{UnboundedReceiver, unbounded},
	executor::block_on,
};
use parity_scale_codec::Encode;
use serde_json::json;
use subxt::utils::H256;

use super::*;
use crate::{
	chain::{DecodableAtBlock, HashAndNumber, RawStorageChanges},
	host_logic::{dotns_gateway::account_names_key, session::SessionInfo},
	platform::AuthState,
	runtime::{
		signing_host::{local_activation::LOOKUP_RETRY_DELAY, ring_vrf::ChainRingResolver},
		tests::services_on_asset_hub,
	},
	session_usernames::SessionUsernames,
	test_support::{
		AnnouncingWatchedStorage, WatchAnnouncement, asset_hub_metadata,
		dotns_usernames_frames_for, finish, legacy_asset_hub_frames, respond_to_lookup_reads,
		wait_until,
	},
	time::ManualTimer,
};

/// How long a test waits for the activation to open its gateway watch.
const WATCH_WAIT: Duration = Duration::from_secs(60);

/// What the scripted Asset Hub answers a username lookup with.
enum AssetHub {
	/// The dotNS contracts are not deployed, so accounts do not have usernames.
	WithoutUsernames,
	/// Every read fails.
	Unreachable,
	/// The account has the lite username `alice.01` and the full username
	/// `myproject`.
	Usernames([u8; 32]),
}

/// A signing host whose Asset Hub answers as `asset_hub` sets, the gateway
/// watches it opens, and the clock the watches and retries wait on.
struct Fixture {
	asset_hub: Arc<Mutex<AssetHub>>,
	platform: Arc<StubPlatform>,
	authority: Arc<SigningHost>,
	watches: UnboundedReceiver<WatchAnnouncement>,
	timer: Arc<ManualTimer>,
}

impl Fixture {
	fn new() -> Self {
		let asset_hub = Arc::new(Mutex::new(AssetHub::WithoutUsernames));
		let answers = asset_hub.clone();
		let platform = Arc::new(StubPlatform {
			rpc_responder: Some(respond_to_lookup_reads(move |request| {
				match *answers.lock().unwrap() {
					AssetHub::WithoutUsernames => legacy_asset_hub_frames(
						request,
						|_| None,
						|_, _| panic!("dotNS contracts are not deployed"),
					),
					AssetHub::Unreachable => vec![unavailable(request)],
					AssetHub::Usernames(owner) => dotns_usernames_frames_for(owner, request),
				}
			})),
			..StubPlatform::default()
		});
		let (announcements, watches) = unbounded();
		let storage = Arc::new(AnnouncingWatchedStorage::new(announcements));
		let timer = storage.timer.clone();
		let services = services_on_asset_hub(platform.clone(), [0xcc; 32]);
		let ring_resolver = ChainRingResolver::new(services.chain.clone());
		let authority = SigningHost::with_chain_readers(services, ring_resolver, storage);
		Self { asset_hub, platform, authority, watches, timer }
	}

	/// Activates the wallet from `ENTROPY` while dotNS has no username for it,
	/// and returns the session and its gateway watch.
	fn activate(&mut self) -> (SessionInfo, WatchAnnouncement) {
		block_on(self.authority.activate_local_session(RootEntropy::new(ENTROPY))).unwrap();
		let watch = finish(WATCH_WAIT, self.watches.next())
			.expect("activation did not open a gateway watch");
		(self.authority.wallet.session_state().current().unwrap(), watch)
	}

	fn current_usernames(&self) -> Option<(Option<String>, Option<String>)> {
		let session = self.authority.wallet.session_state().current()?;
		session.has_username().then_some((session.lite_username, session.full_username))
	}

	fn reported_usernames(&self) -> Option<(Option<String>, Option<String>)> {
		match self.platform.auth_states.lock().unwrap().last() {
			Some(AuthState::Connected(info)) => {
				Some((info.lite_username.clone(), info.full_username.clone()))
			},
			_ => None,
		}
	}
}

/// A JSON-RPC error answering `request`.
fn unavailable(request: &str) -> String {
	let parsed: serde_json::Value =
		serde_json::from_str(request).expect("invalid JSON-RPC request");
	json!({ "jsonrpc": "2.0", "id": parsed["id"], "error": { "code": -32000, "message": "unavailable" } })
		.to_string()
}

/// The gateway's record of a lite name with a chat key, for the first watched
/// account, as the node reports it.
fn lite_name_registration() -> RawStorageChanges {
	let lite = Some((b"alice.01".to_vec(), Some([7u8; 65])));
	let full: Option<(Vec<u8>, Option<[u8; 65]>)> = None;
	DecodableAtBlock {
		at: HashAndNumber { hash: H256::repeat_byte(5), number: 5 },
		metadata: asset_hub_metadata(),
		value: vec![(0, Some((lite, full).encode()))],
	}
}

fn alice() -> Option<(Option<String>, Option<String>)> {
	Some((Some("alice.01".to_string()), Some("myproject".to_string())))
}

/// A host can start its session during sign-up, before the gateway registers
/// the user's username. Once it does, the session must carry the username for
/// `getUserId`, and the host must see the session connected under it, without
/// a restart.
#[test]
fn username_from_gateway_registration() {
	let mut fixture = Fixture::new();
	let (session, watch) = fixture.activate();

	*fixture.asset_hub.lock().unwrap() = AssetHub::Usernames(session.identity_account_id.unwrap());
	watch.changes.unbounded_send(Ok(lite_name_registration())).unwrap();
	wait_until(
		|| fixture.reported_usernames().is_some_and(|reported| reported.1.is_some()),
		"the host never saw the usernames",
	);

	assert_eq!(
		(watch.keys, fixture.current_usernames(), fixture.reported_usernames()),
		(
			vec![
				account_names_key(&session.identity_account_id.unwrap()),
				account_names_key(&session.public_key)
			],
			alice(),
			alice()
		)
	);
}

/// The lookup that follows a registration runs while the phone is busy
/// signing up, so a failed one must be tried again rather than leave the
/// session without its username until a restart.
#[test]
fn lookup_retry_after_failure() {
	let mut fixture = Fixture::new();
	let (session, watch) = fixture.activate();

	*fixture.asset_hub.lock().unwrap() = AssetHub::Unreachable;
	watch.changes.unbounded_send(Ok(lite_name_registration())).unwrap();
	wait_until(|| fixture.timer.sleeps() > 0, "the failed lookup was never retried");
	*fixture.asset_hub.lock().unwrap() = AssetHub::Usernames(session.identity_account_id.unwrap());
	fixture.timer.advance(LOOKUP_RETRY_DELAY);
	wait_until(|| fixture.current_usernames().is_some(), "the retry never stored the usernames");

	assert_eq!(fixture.current_usernames(), alice());
}

/// A wallet that activates again, or locks, must stop watching the chain for
/// the username of a session it no longer has.
#[test]
fn gateway_watch_lifetime() {
	let mut fixture = Fixture::new();
	let (_, first) = fixture.activate();
	let (_, second) = fixture.activate();
	wait_until(|| first.changes.is_closed(), "the gateway watch continued after a new activation");

	block_on(HostSession::disconnect(&*fixture.authority));

	wait_until(|| second.changes.is_closed(), "the gateway watch continued after disconnect");
}
