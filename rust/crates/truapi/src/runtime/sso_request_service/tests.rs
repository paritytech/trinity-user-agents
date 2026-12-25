use super::*;
use crate::{
	host_logic::{
		dotns_gateway::dispatcher_address_key,
		session_times::{SESSION_LIFETIME_SECS, SessionTimes, StoredSessionTimes},
	},
	platform::{AuthState, CoreStorage, ProductId},
	runtime::{HostRole, ProductRuntimeHost, allowances},
	test_support::{
		DOTNS_NAMED_ACCOUNT, StubPlatform, dotns_usernames_frames, dotns_usernames_responder,
		legacy_asset_hub_frames, respond_to_lookup_reads, sso_session_info,
		unnamed_sso_session_info,
	},
};
use futures::{FutureExt, executor::block_on, future::BoxFuture};
use parity_scale_codec::Encode;
use std::collections::BTreeMap;
use truapi::latest::GenericError;

#[derive(Default)]
pub(super) struct CleanupStorage {
	pub(super) values: Mutex<BTreeMap<Vec<u8>, Vec<u8>>>,
	pause: Mutex<Option<(CoreStorageKey, oneshot::Receiver<()>)>>,
	failure: Mutex<Option<CoreStorageKey>>,
	read_failure: Mutex<Option<CoreStorageKey>>,
	pub(super) write_failure: Mutex<Option<CoreStorageKey>>,
	write_pause: Mutex<Option<(CoreStorageKey, oneshot::Receiver<()>)>>,
	pub(super) read_pause: Mutex<Option<ReadPause>>,
	write_after_clear: Mutex<Option<WriteAfterClear>>,
}

/// Values another tab writes right after the next clear of the key.
type WriteAfterClear = (CoreStorageKey, BTreeMap<Vec<u8>, Vec<u8>>);

/// A read of `key`, after `skip` others, that reports it has started and
/// answers once resumed.
pub(super) struct ReadPause {
	pub(super) key: CoreStorageKey,
	pub(super) skip: usize,
	pub(super) started: oneshot::Sender<()>,
	pub(super) resume: oneshot::Receiver<()>,
}

impl CleanupStorage {
	/// What the core stores, without the owner of unscoped product storage
	/// values. A pairing host records it when it installs a session, and it
	/// belongs to product storage, so it stays after the session ends.
	pub(super) fn session_values(&self) -> BTreeMap<Vec<u8>, Vec<u8>> {
		let mut values = self.values.lock().unwrap().clone();
		values.remove(&CoreStorageKey::UnscopedProductStorageOwner.encode());
		values
	}

	/// Holds an activation between its two reads of the `AuthSession` slot,
	/// at the second, until the returned sender fires, and reports through the
	/// receiver that it is held there.
	fn pause_activation_between_its_reads(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
		let (started, has_started) = oneshot::channel();
		let (resume, resumed) = oneshot::channel();
		let key = CoreStorageKey::AuthSession;
		*self.read_pause.lock().unwrap() =
			Some(ReadPause { key, skip: 1, started, resume: resumed });
		(has_started, resume)
	}
}

#[async_trait::async_trait]
impl CoreStorage for CleanupStorage {
	async fn read_core_storage(
		&self,
		key: CoreStorageKey,
	) -> Result<Option<Vec<u8>>, GenericError> {
		let pause = {
			let mut pause = self.read_pause.lock().unwrap();
			match pause.as_mut() {
				Some(held) if held.key == key && held.skip > 0 => {
					held.skip -= 1;
					None
				},
				Some(held) if held.key == key => pause.take(),
				_ => None,
			}
		};
		if let Some(pause) = pause {
			let _ = pause.started.send(());
			let _ = pause.resume.await;
		}
		if self.read_failure.lock().unwrap().as_ref() == Some(&key) {
			return Err(GenericError { reason: "storage read failed".to_string() });
		}
		Ok(self.values.lock().unwrap().get(&key.encode()).cloned())
	}

	async fn write_core_storage(
		&self,
		key: CoreStorageKey,
		value: Vec<u8>,
	) -> Result<(), GenericError> {
		if self.write_failure.lock().unwrap().as_ref() == Some(&key) {
			return Err(GenericError { reason: "storage write failed".to_string() });
		}
		let pause = take_pause(&self.write_pause, &key);
		self.values.lock().unwrap().insert(key.encode(), value);
		if let Some(pause) = pause {
			let _ = pause.await;
		}
		Ok(())
	}

	async fn clear_core_storage(&self, key: CoreStorageKey) -> Result<(), GenericError> {
		if let Some(pause) = take_pause(&self.pause, &key) {
			let _ = pause.await;
		}
		if self.failure.lock().unwrap().as_ref() == Some(&key) {
			return Err(GenericError { reason: "storage deletion failed".to_string() });
		}
		self.values.lock().unwrap().remove(&key.encode());
		let written =
			self.write_after_clear.lock().unwrap().take_if(|(cleared, _)| *cleared == key);
		if let Some((_, written)) = written {
			self.values.lock().unwrap().extend(written);
		}
		Ok(())
	}

	async fn compare_exchange_core_storage(
		&self,
		key: CoreStorageKey,
		expected: Option<Vec<u8>>,
		replacement: Vec<u8>,
		_notify_on_success: bool,
	) -> Result<bool, GenericError> {
		if self.values.lock().unwrap().get(&key.encode()) != expected.as_ref() {
			return Ok(false);
		}
		self.write_core_storage(key, replacement).await.map(|()| true)
	}

	fn core_storage_changed(&self, _key: CoreStorageKey) {}
}

/// The pause armed for `key`, taken so it applies to one call.
fn take_pause(
	pause: &Mutex<Option<(CoreStorageKey, oneshot::Receiver<()>)>>,
	key: &CoreStorageKey,
) -> Option<oneshot::Receiver<()>> {
	let mut pause = pause.lock().unwrap();
	if pause.as_ref().is_some_and(|(paused, _)| paused == key) {
		pause.take().map(|(_, receiver)| receiver)
	} else {
		None
	}
}

#[test]
fn interrupted_cleanup_retains_its_scope_and_later_auth_deletion() {
	for cancel in [false, true] {
		let storage = Arc::new(CleanupStorage::default());
		let platform = Arc::new(StubPlatform {
			core_storage_override: Some(storage.clone()),
			..Default::default()
		});
		let (_, pairing) =
			ProductRuntimeHost::new_compat_with_pairing(platform, Spawner::for_test());
		let host = pairing.session().clone();
		let session = sso_session_info();
		block_on(host.set_connected_session_for_tests(session.clone()));
		let blob = encode_persisted_session(&session);
		let session_id = allowances::session_storage_id(session.sso.as_ref().unwrap());
		let product_id = ProductId::for_test("myapp.dot");
		for key in [
			CoreStorageKey::AuthSession,
			CoreStorageKey::AutoSigningKeys,
			CoreStorageKey::AllowanceKeys { session_id: session_id.clone() },
			CoreStorageKey::ProductSubtree { session_id, product_id: product_id.clone() },
		] {
			block_on(storage.write_core_storage(key, blob.clone())).unwrap();
		}
		pairing
			.accounts()
			.cache_product_subtree_for_test(&session, &product_id, [0xAB; 32]);
		let (release, pause) = oneshot::channel();
		*storage.pause.lock().unwrap() = Some((CoreStorageKey::AutoSigningKeys, pause));
		*storage.failure.lock().unwrap() = Some(CoreStorageKey::AutoSigningKeys);
		let mut initial = Box::pin(host.clear_disconnected_session(false, None));
		assert!(initial.as_mut().now_or_never().is_none());
		let mut repeated = Box::pin(host.clear_disconnected_session(true, None));
		assert!(repeated.as_mut().now_or_never().is_none());
		if cancel {
			drop(initial);
		} else {
			release.send(()).unwrap();
			block_on(initial);
		}
		block_on(repeated);
		assert_eq!(
			storage.session_values(),
			BTreeMap::from([(CoreStorageKey::AutoSigningKeys.encode(), blob.clone())])
		);
		block_on(host.activate_external_session(&blob)).unwrap();
		assert_eq!(
			(host.session_state.current(), storage.session_values()),
			(
				Some(session.clone()),
				BTreeMap::from([(CoreStorageKey::AutoSigningKeys.encode(), blob.clone())])
			)
		);

		*storage.failure.lock().unwrap() = None;
		block_on(host.activate_external_session(&blob)).unwrap();
		assert_eq!(
			(host.session_state.current(), storage.session_values()),
			(Some(session), BTreeMap::new())
		);
	}
}

#[test]
fn clearing_the_old_session_during_login_keeps_the_new_one_connected() {
	let storage = Arc::new(CleanupStorage::default());
	let platform = Arc::new(StubPlatform {
		core_storage_override: Some(storage.clone()),
		..Default::default()
	});
	let states = Arc::new(Mutex::new(Vec::new()));
	let recorded = states.clone();
	*platform.on_auth_state.lock().unwrap() =
		Some(Arc::new(move |state: &AuthState| recorded.lock().unwrap().push(state.clone())));
	let (_, pairing) = ProductRuntimeHost::new_compat_with_pairing(platform, Spawner::for_test());
	let host = pairing.session().clone();
	let previous = sso_session_info();
	block_on(host.set_connected_session_for_tests(previous.clone()));
	let mut next = previous;
	next.sso.as_mut().unwrap().identity_account_id = [0x55; 32];
	let (release, pause) = oneshot::channel();
	*storage.pause.lock().unwrap() = Some((CoreStorageKey::AutoSigningKeys, pause));
	let generation = host.begin_login_attempt();
	let mut login = Box::pin(host.commit_login_session(&next, generation));
	assert!(login.as_mut().now_or_never().is_none());
	let mut clear = Box::pin(host.clear_disconnected_session(true, None));
	assert!(clear.as_mut().now_or_never().is_none());
	release.send(()).unwrap();
	assert_eq!(block_on(login), Ok(true));
	block_on(clear);
	assert_eq!(
		(host.session_state.current(), states.lock().unwrap().last().cloned()),
		(
			Some(next.clone()),
			Some(AuthState::Connected(Box::new(SsoRequestService::session_ui_info(&next))))
		)
	);
}

#[test]
fn login_store_notifications_follow_the_persisted_value() {
	for changed in [false, true] {
		let storage = Arc::new(CleanupStorage::default());
		let platform = Arc::new(StubPlatform {
			core_storage_override: Some(storage.clone()),
			..Default::default()
		});
		let (_, pairing) =
			ProductRuntimeHost::new_compat_with_pairing(platform, Spawner::for_test());
		let host = pairing.session().clone();
		let session = sso_session_info();
		let generation = host.begin_login_attempt();
		let (release, pause) = oneshot::channel();
		*storage.write_pause.lock().unwrap() = Some((CoreStorageKey::AuthSession, pause));
		let mut login = Box::pin(host.commit_login_session(&session, generation));
		assert!(login.as_mut().now_or_never().is_none());
		let mut stored = session.clone();
		if changed {
			stored.public_key = [0x56; 32];
			block_on(storage.write_core_storage(
				CoreStorageKey::AuthSession,
				encode_persisted_session(&stored),
			))
			.unwrap();
		}
		host.notify_session_store_changed();
		release.send(()).unwrap();
		let login = block_on(login);
		block_on(host.record_paired_session_times(&session));
		let mut values = storage.session_values();
		let times = values.remove(&CoreStorageKey::SessionTimes.encode());
		let times_recorded = matches!(
			SessionTimes::from_stored(times.as_deref(), session.sso.as_ref().unwrap()),
			StoredSessionTimes::Current(_)
		);
		assert_eq!(
			(login, host.session_state.current(), values, times_recorded),
			(
				Ok(!changed),
				(!changed).then_some(session),
				BTreeMap::from([(
					CoreStorageKey::AuthSession.encode(),
					encode_persisted_session(&stored),
				)]),
				!changed,
			),
			"a login that loses the session slot must not record its times over the winner's"
		);
	}
}

/// Neither a failed connection nor an RPC error reading the gateway slot
/// confirms that the gateway is absent. Both leave cached usernames untouched.
#[test]
fn a_failed_username_lookup_changes_nothing() {
	let failed_storage_read = StubPlatform {
		rpc_responder: Some(respond_to_lookup_reads(|request| {
			let parsed: serde_json::Value = serde_json::from_str(request).unwrap();
			if parsed["method"] == "state_getStorage" {
				return vec![
					serde_json::json!({
						"jsonrpc": "2.0",
						"id": parsed["id"],
						"error": {"code": -32000, "message": "storage unavailable"}
					})
					.to_string(),
				];
			}
			legacy_asset_hub_frames(request, |_| unreachable!(), |_, _| unreachable!())
		})),
		..Default::default()
	};
	for chains in [offline(), failed_storage_read] {
		let storage = Arc::new(CleanupStorage::default());
		let session = sso_session_info();
		let host = host_with_session(&storage, chains, &session);
		let blob = encode_persisted_session(&session);

		block_on(host.look_up_usernames(session.clone(), Some(blob.clone())));

		let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
		assert_eq!((host.session_state.current(), stored), (Some(session), Some(blob)));
	}
}

/// A platform whose chains do not connect, so no username lookup answers.
fn offline() -> StubPlatform {
	StubPlatform { chain_connect_error: Some("offline"), ..Default::default() }
}

/// A pairing host on `chains` that keeps core storage in `storage`, with no
/// session selected.
fn pairing_host(storage: &Arc<CleanupStorage>, chains: StubPlatform) -> Arc<SsoRequestService> {
	let platform =
		Arc::new(StubPlatform { core_storage_override: Some(storage.clone()), ..chains });
	let (_, pairing) = ProductRuntimeHost::new_compat_with_pairing(platform, Spawner::for_test());
	pairing.session().clone()
}

/// A [`pairing_host`] with `session` installed and stored in the `AuthSession`
/// slot.
fn host_with_session(
	storage: &Arc<CleanupStorage>,
	chains: StubPlatform,
	session: &SessionInfo,
) -> Arc<SsoRequestService> {
	let host = pairing_host(storage, chains);
	let blob = encode_persisted_session(session);
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, blob)).unwrap();
	block_on(host.set_connected_session_for_tests(session.clone()));
	host
}

/// `session` with a username a lookup found for it.
fn named(session: &SessionInfo) -> SessionInfo {
	SessionInfo { lite_username: Some("alice.01".to_string()), ..session.clone() }
}

/// An activation reads the session slot twice and gives up on a change between
/// the reads. The usernames a lookup found are the core's own rewrite of that
/// slot, which nothing notifies the core of, so a rename between the reads
/// would fail the activation with nothing to retry it. A rename waits while an
/// activation is in progress, and then installs and stores the named session.
#[test]
fn naming_a_session_waits_for_an_activation_in_progress() {
	let storage = Arc::new(CleanupStorage::default());
	let installed = unnamed_sso_session_info();
	let host = host_with_session(&storage, offline(), &installed);
	let named = named(&installed);

	let blob = encode_persisted_session(&installed);
	let selected_and_stored = || {
		let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
		(host.session_state.current(), stored)
	};

	let activation = block_on(host.session_store_activation.lock());
	let mut naming = Box::pin(host.name_session(
		&installed,
		named.clone(),
		Some(blob.clone()),
		host.session_epoch(),
	));
	let waited = naming.as_mut().now_or_never().is_none();
	let during_the_activation = selected_and_stored();
	drop(activation);
	if waited {
		block_on(naming);
	}

	assert_eq!(
		(waited, during_the_activation, selected_and_stored()),
		(
			true,
			(Some(installed.clone()), Some(blob)),
			(Some(named.clone()), Some(encode_persisted_session(&named)))
		)
	);
}

/// By the time a lookup answers, another writer may have replaced the stored
/// session. The usernames still belong to the installed session, but the slot
/// is the other writer's and is left as it is.
#[test]
fn naming_a_session_leaves_a_slot_another_writer_replaced() {
	let storage = Arc::new(CleanupStorage::default());
	let installed = unnamed_sso_session_info();
	let host = host_with_session(&storage, offline(), &installed);
	let (blob, named) = (encode_persisted_session(&installed), named(&installed));
	let replaced = b"another writer's session".to_vec();
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, replaced.clone())).unwrap();

	block_on(host.name_session(&installed, named.clone(), Some(blob), host.session_epoch()));

	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!((host.session_state.current(), stored), (Some(named), Some(replaced)));
}

/// The slot can hold the selected session under other usernames, as when a
/// lookup cleared them and could not rewrite the slot. When a product then
/// asks who the user is and the lookup answers, what it found is stored over
/// that blob, so the next start has the username whether or not it is online.
#[test]
fn usernames_found_for_a_product_replace_a_blob_of_the_same_session() {
	let storage = Arc::new(CleanupStorage::default());
	let installed = SessionInfo {
		identity_account_id: Some(DOTNS_NAMED_ACCOUNT),
		..unnamed_sso_session_info()
	};
	let chains =
		StubPlatform { rpc_responder: Some(dotns_usernames_responder()), ..Default::default() };
	let host = host_with_session(&storage, chains, &installed);
	let other_usernames = encode_persisted_session(&SessionInfo {
		lite_username: Some("stale.07".to_string()),
		..installed
	});
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, other_usernames)).unwrap();

	block_on(host.refresh_current_session_identity()).unwrap();

	let session = host.session_state.current().expect("the session stays installed");
	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!(
		(session.lite_username.clone(), stored),
		(Some("alice.01".to_string()), Some(encode_persisted_session(&session)))
	);
}

/// A lookup renames the selected session in place, and it stays the same
/// session. Installing it again, from the host or from the slot, must not end
/// it, which would delete its allowance keys and wake the SSO requests waiting
/// on its channel, and it keeps the usernames the lookup found rather than the
/// blob's.
#[test]
fn installing_the_selected_session_again_keeps_it() {
	let installed = unnamed_sso_session_info();
	let named = named(&installed);
	let sso = installed.sso.clone().expect("the fixture has an SSO channel");
	let allowance_keys =
		CoreStorageKey::AllowanceKeys { session_id: allowances::session_storage_id(&sso) };
	let reinstalled = |reinstall: &dyn Fn(&SsoRequestService)| {
		let storage = Arc::new(CleanupStorage::default());
		let host = host_with_session(&storage, offline(), &installed);
		block_on(host.name_session(&installed, named.clone(), None, host.session_epoch()));
		block_on(storage.write_core_storage(allowance_keys.clone(), vec![0xAA])).unwrap();
		let (_waiting, disconnected) = host.session_disconnects.subscribe(&sso);

		reinstall(&host);

		let kept = block_on(storage.read_core_storage(allowance_keys.clone())).unwrap();
		(host.session_state.current(), kept, disconnected.now_or_never())
	};
	let blob = encode_persisted_session(&installed);

	assert_eq!(
		[
			reinstalled(&|host| block_on(host.activate_external_session(&blob)).unwrap()),
			reinstalled(&|host| block_on(host.activate_stored_session()).unwrap()),
		],
		[(Some(named.clone()), Some(vec![0xAA]), None), (Some(named), Some(vec![0xAA]), None)]
	);
}

/// Another origin's lookup can store usernames this core's own lookup has not
/// found yet, or cannot find while offline. Installing that blob over the
/// selected copy of the same session without usernames takes them, and still
/// keeps the session: its allowance keys stay and its SSO channel is not woken.
#[test]
fn installing_a_named_copy_of_the_selected_session_takes_its_usernames() {
	let installed = unnamed_sso_session_info();
	let named = named(&installed);
	let named_blob = encode_persisted_session(&named);
	let sso = installed.sso.clone().expect("the fixture has an SSO channel");
	let allowance_keys =
		CoreStorageKey::AllowanceKeys { session_id: allowances::session_storage_id(&sso) };
	let reinstalled = |reinstall: &dyn Fn(&SsoRequestService)| {
		let storage = Arc::new(CleanupStorage::default());
		let host = host_with_session(&storage, offline(), &installed);
		block_on(storage.write_core_storage(CoreStorageKey::AuthSession, named_blob.clone()))
			.unwrap();
		block_on(storage.write_core_storage(allowance_keys.clone(), vec![0xAA])).unwrap();
		let (_waiting, disconnected) = host.session_disconnects.subscribe(&sso);

		reinstall(&host);

		let kept = block_on(storage.read_core_storage(allowance_keys.clone())).unwrap();
		(host.session_state.current(), kept, disconnected.now_or_never())
	};

	assert_eq!(
		[
			reinstalled(&|host| block_on(host.activate_external_session(&named_blob)).unwrap()),
			reinstalled(&|host| block_on(host.activate_stored_session()).unwrap()),
		],
		[(Some(named.clone()), Some(vec![0xAA]), None), (Some(named), Some(vec![0xAA]), None)]
	);
}

/// A lookup that answers puts what it found in the session and in the stored
/// blob, so the next start has it. A lookup that confirms Asset Hub has no
/// dotNS deployment clears usernames stored from other chains.
#[test]
fn a_lookup_that_answers_names_the_session_and_the_stored_blob() {
	let unnamed = SessionInfo {
		identity_account_id: Some(DOTNS_NAMED_ACCOUNT),
		..unnamed_sso_session_info()
	};
	let stale = SessionInfo {
		lite_username: Some("stale.07".to_string()),
		full_username: Some("oldproject".to_string()),
		..unnamed_sso_session_info()
	};
	let no_dotns: fn(&str) -> Vec<String> = |request| {
		legacy_asset_hub_frames(
			request,
			|key| {
				assert_eq!(key, dispatcher_address_key().as_slice());
				None
			},
			|_, _| panic!("no contract is deployed"),
		)
	};
	let looked_up = |asset_hub: fn(&str) -> Vec<String>, installed: SessionInfo| {
		let storage = Arc::new(CleanupStorage::default());
		let chains = StubPlatform {
			rpc_responder: Some(respond_to_lookup_reads(asset_hub)),
			..Default::default()
		};
		let host = host_with_session(&storage, chains, &installed);
		let blob = encode_persisted_session(&installed);

		block_on(host.look_up_usernames(installed, Some(blob)));

		let session = host.session_state.current().expect("the session stays installed");
		let read = |key| block_on(storage.read_core_storage(key)).unwrap();
		let stored = read(CoreStorageKey::AuthSession).expect("the session stays stored");
		(
			(session.lite_username.clone(), session.full_username.clone()),
			stored == encode_persisted_session(&session),
		)
	};

	assert_eq!(
		[looked_up(dotns_usernames_frames, unnamed), looked_up(no_dotns, stale)],
		[
			((Some("alice.01".to_string()), Some("myproject".to_string())), true),
			((None, None), true),
		]
	);
}

/// The result of `thread`, which has to finish within `wait_until`'s deadline,
/// so a regression fails the test instead of hanging it.
fn finished<T>(thread: std::thread::JoinHandle<T>, what: &str) -> T {
	crate::test_support::wait_until(|| thread.is_finished(), what);
	thread.join().expect("the thread does not panic")
}

/// While an activation is between its two reads of the slot, another origin
/// sharing it can write it. A write that leaves the selected session there,
/// under the usernames that origin's lookup found, is not another session:
/// the activation ends nothing, whichever blob it read first, and the session
/// keeps its keys. Another account, an emptied slot or one that no longer
/// reads, as after a sign-in or sign-out elsewhere, still ends the selected
/// session. With none selected, as at start, nothing is ended, so the stored
/// auto-signing keys stay for the session the change notification installs.
#[test]
fn a_slot_written_during_an_activation_ends_the_selected_session_only_for_another_one() {
	let installed = unnamed_sso_session_info();
	let other_account = SessionInfo { public_key: [0x56; 32], ..installed.clone() };
	let sso = installed.sso.clone().expect("the fixture has an SSO channel");
	let allowance_keys =
		CoreStorageKey::AllowanceKeys { session_id: allowances::session_storage_id(&sso) };
	let blob = |session: &SessionInfo| Some(encode_persisted_session(session));
	let raced = |selected: Option<&SessionInfo>, first: &SessionInfo, then: Option<Vec<u8>>| {
		let storage = Arc::new(CleanupStorage::default());
		let host = match selected {
			Some(selected) => host_with_session(&storage, offline(), selected),
			None => pairing_host(&storage, offline()),
		};
		let write = |key, value| block_on(storage.write_core_storage(key, value)).unwrap();
		write(allowance_keys.clone(), vec![0xAA]);
		write(CoreStorageKey::AutoSigningKeys, vec![0xBB]);
		write(CoreStorageKey::AuthSession, encode_persisted_session(first));

		let (between_the_reads, resume) = storage.pause_activation_between_its_reads();
		let activation = std::thread::spawn({
			let host = host.clone();
			move || block_on(host.activate_stored_session())
		});
		let reading = std::thread::spawn(move || block_on(between_the_reads));
		finished(reading, "the activation reads the slot again").expect("the activation is paused");
		match then {
			Some(value) => write(CoreStorageKey::AuthSession, value),
			None => block_on(storage.clear_core_storage(CoreStorageKey::AuthSession)).unwrap(),
		}
		resume.send(()).expect("the activation is still reading");
		let activated = finished(activation, "the activation ends");

		let kept = |key| block_on(storage.read_core_storage(key)).unwrap().is_some();
		(
			activated.is_err(),
			host.session_state.current(),
			kept(allowance_keys.clone()),
			kept(CoreStorageKey::AutoSigningKeys),
		)
	};
	let selected = Some(&installed);

	assert_eq!(
		[
			raced(selected, &installed, blob(&named(&installed))),
			raced(selected, &other_account, blob(&named(&installed))),
			raced(selected, &other_account, blob(&named(&other_account))),
			raced(selected, &installed, None),
			raced(selected, &installed, Some(b"no longer a session".to_vec())),
			raced(None, &installed, blob(&other_account)),
		],
		[
			(true, Some(installed.clone()), true, true),
			(true, Some(installed), true, true),
			(true, None, false, false),
			(true, None, false, false),
			(true, None, false, false),
			(true, None, true, true),
		]
	);
}

/// A product asking for the usernames of a session can name it before the
/// lookup started when it was installed from the slot answers, and does not
/// store them when it could not read the slot. That lookup, which knows the
/// blob it came from, then finds the session already named and still stores
/// the usernames. In the other order the product's lookup finds nothing left
/// to do, so the slot ends up with the usernames either way.
#[test]
fn a_lookup_that_finds_its_session_already_named_still_stores_it() {
	let stored_after = |knows_the_slot_in_turn: [bool; 2]| {
		let storage = Arc::new(CleanupStorage::default());
		let installed = unnamed_sso_session_info();
		let host = host_with_session(&storage, offline(), &installed);
		let (blob, named) = (encode_persisted_session(&installed), named(&installed));
		for knows_the_slot in knows_the_slot_in_turn {
			let stored = knows_the_slot.then(|| blob.clone());
			block_on(host.name_session(&installed, named.clone(), stored, host.session_epoch()));
		}
		let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
		(
			host.session_state.current() == Some(named.clone()),
			stored == Some(encode_persisted_session(&named)),
		)
	};

	assert_eq!([stored_after([false, true]), stored_after([true, false])], [(true, true); 2]);
}

/// A product asking for the username of a session that has none makes the
/// core look it up. The usernames go into the session, but a session the host
/// installed with `activateExternalSession` is the host's to keep, so the
/// `AuthSession` slot stays empty.
#[test]
fn a_username_refresh_does_not_store_an_external_session() {
	let storage = Arc::new(CleanupStorage::default());
	let dotns =
		StubPlatform { rpc_responder: Some(dotns_usernames_responder()), ..Default::default() };
	let host = pairing_host(&storage, dotns);
	let unnamed = SessionInfo {
		identity_account_id: Some(DOTNS_NAMED_ACCOUNT),
		..unnamed_sso_session_info()
	};
	let epoch = host.advance_session_lifecycle();
	assert!(
		host.install_session_if_current(unnamed, epoch, true, None),
		"nothing advanced the epoch since it was taken, so the external session installs"
	);

	block_on(host.refresh_current_session_identity()).unwrap();

	let session = host.session_state.current().expect("the session stays selected");
	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!(
		((session.lite_username, session.full_username), stored),
		((Some("alice.01".to_string()), Some("myproject".to_string())), None)
	);
}

/// Another origin sharing the slot can sign in to another account before the
/// change notification for its write reaches this core. A product asking for
/// the username of the session still selected here names that session, but
/// the slot now holds the other account's sign-in, which must not be
/// overwritten with this session.
#[test]
fn a_username_refresh_does_not_overwrite_another_accounts_sign_in() {
	let storage = Arc::new(CleanupStorage::default());
	let dotns =
		StubPlatform { rpc_responder: Some(dotns_usernames_responder()), ..Default::default() };
	let host = host_with_session(&storage, dotns, &session_to_look_up());
	let other_account = SessionInfo { public_key: [0x56; 32], ..sso_session_info() };
	let other_sign_in = encode_persisted_session(&other_account);
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, other_sign_in.clone()))
		.unwrap();

	block_on(host.refresh_current_session_identity()).unwrap();

	let session = host.session_state.current().expect("the session stays selected");
	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!(
		(session.lite_username, stored),
		(Some("alice.01".to_string()), Some(other_sign_in))
	);
}

/// A selected session with no username, whose lookup answers.
fn session_to_look_up() -> SessionInfo {
	SessionInfo { identity_account_id: Some(DOTNS_NAMED_ACCOUNT), ..unnamed_sso_session_info() }
}

/// What an activation and a product's username request leave behind when
/// [`session_to_look_up`] is selected and the slot holds `slot`. The request
/// starts while the activation is between its two reads of the slot.
fn refresh_while_an_activation_reads(
	slot: &SessionInfo,
) -> (Result<(), String>, Option<SessionInfo>, Option<Vec<u8>>) {
	let storage = Arc::new(CleanupStorage::default());
	let dotns =
		StubPlatform { rpc_responder: Some(dotns_usernames_responder()), ..Default::default() };
	let host = host_with_session(&storage, dotns, &session_to_look_up());
	let blob = encode_persisted_session(slot);
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, blob)).unwrap();

	let (between_the_reads, resume) = storage.pause_activation_between_its_reads();
	let activation = std::thread::spawn({
		let host = host.clone();
		move || block_on(host.activate_stored_session())
	});
	let reading = std::thread::spawn(move || block_on(between_the_reads));
	finished(reading, "the activation reads the slot again").expect("it is paused");
	let (refreshed, refreshing) = std::sync::mpsc::channel();
	let refresh = std::thread::spawn({
		let host = host.clone();
		move || {
			block_on(host.refresh_current_session_identity()).unwrap();
			let _ = refreshed.send(());
		}
	});
	// A refresh that did not wait would land here, between the activation's reads.
	let _ = refreshing.recv_timeout(std::time::Duration::from_millis(200));
	resume.send(()).expect("the activation is still reading");
	let activated = finished(activation, "the activation ends");
	finished(refresh, "the refresh ends");

	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	(activated, host.session_state.current(), stored)
}

/// A product's username request renames the selected session and stores it,
/// which is a change to the slot. Made between an activation's two reads, it
/// would make that activation reject, and nothing tells the core of its own
/// writes, so the request waits for the activation and stores after it.
#[test]
fn a_username_refresh_waits_for_an_activation_in_progress() {
	let selected = session_to_look_up();
	let named = SessionInfo {
		lite_username: Some("alice.01".to_string()),
		full_username: Some("myproject".to_string()),
		..selected.clone()
	};

	let (activated, current, stored) = refresh_while_an_activation_reads(&selected);

	assert_eq!(
		(activated, current, stored),
		(Ok(()), Some(named.clone()), Some(encode_persisted_session(&named)))
	);
}

/// Another origin can sign in to another account and store it while a product
/// here asks for the username of the selected session. The request neither
/// lands between the reads of the activation installing that sign-in nor
/// stores over another account's blob, so the old session does not come back
/// in the slot. The new account is installed and keeps its blob.
#[test]
fn a_username_refresh_does_not_overwrite_a_sign_in_an_activation_is_reading() {
	let signed_in = SessionInfo {
		public_key: [0x56; 32],
		identity_account_id: None,
		lite_username: Some("bob.01".to_string()),
		..unnamed_sso_session_info()
	};

	let (activated, current, stored) = refresh_while_an_activation_reads(&signed_in);

	assert_eq!(
		(activated, current, stored),
		(Ok(()), Some(signed_in.clone()), Some(encode_persisted_session(&signed_in)))
	);
}

/// A lookup can answer after its session was replaced, by a sign-in to
/// another account here, while the slot still holds the old blob. What it
/// found belongs to a session no longer selected, so it is not stored.
#[test]
fn a_lookup_for_a_session_no_longer_selected_stores_nothing() {
	let storage = Arc::new(CleanupStorage::default());
	let installed = unnamed_sso_session_info();
	let host = host_with_session(&storage, offline(), &installed);
	let blob = encode_persisted_session(&installed);
	let other_account = SessionInfo { public_key: [0x56; 32], ..installed.clone() };
	let epoch = host.session_epoch();
	block_on(host.set_connected_session_for_tests(other_account.clone()));

	block_on(host.name_session(&installed, named(&installed), Some(blob.clone()), epoch));

	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!((host.session_state.current(), stored), (Some(other_account), Some(blob)));
}

/// An authoritative empty answer belongs to the activation that requested it.
/// Even reinstalling exactly the same session fences off the old answer.
#[test]
fn an_empty_lookup_from_an_earlier_activation_does_not_clear_usernames() {
	let storage = Arc::new(CleanupStorage::default());
	let installed = named(&unnamed_sso_session_info());
	let host = host_with_session(&storage, offline(), &installed);
	let blob = encode_persisted_session(&installed);
	let epoch = host.session_epoch();
	block_on(host.set_connected_session_for_tests(installed.clone()));

	let unnamed = SessionInfo { lite_username: None, full_username: None, ..installed.clone() };
	block_on(host.name_session(&installed, unnamed, Some(blob.clone()), epoch));

	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!((host.session_state.current(), stored), (Some(installed), Some(blob)));
}

/// Tasks spawned on a [`Spawner`] that runs nothing by itself, in the order
/// they were spawned, so a test polls each one when it chooses.
type HandPolled = Arc<Mutex<Vec<BoxFuture<'static, ()>>>>;

/// A spawner that queues its tasks in [`HandPolled`].
fn polled_by_hand() -> (Spawner, HandPolled) {
	let tasks = HandPolled::default();
	let queue = tasks.clone();
	(Spawner::with_test_scheduler(move |task| queue.lock().unwrap().push(task)), tasks)
}

/// `task` polled once, as an executor would: `None` once it has finished,
/// which drops it, otherwise the task to poll again.
fn poll_once(mut task: BoxFuture<'static, ()>) -> Option<BoxFuture<'static, ()>> {
	task.as_mut().now_or_never().is_none().then_some(task)
}

/// What `run` returns, and the tasks spawned on `tasks` while it ran.
fn spawned_while<T>(
	tasks: &HandPolled,
	run: impl FnOnce() -> T,
) -> (T, Vec<BoxFuture<'static, ()>>) {
	let before = tasks.lock().unwrap().len();
	let ran = run();
	(ran, tasks.lock().unwrap().split_off(before))
}

/// A host can drop its runtime while the username lookup of an activation
/// waits on dotNS. The service owns the lookup, so dropping the service ends
/// it, and the dotNS read it started stops with it, as a read does once its
/// last waiter has gone. Nothing else stops them: here the read has not even
/// started. The lookup does not keep the service alive meanwhile.
#[test]
fn a_lookup_stops_when_its_service_is_dropped() {
	let (spawner, tasks) = polled_by_hand();
	let storage = Arc::new(CleanupStorage::default());
	let platform = Arc::new(StubPlatform {
		core_storage_override: Some(storage.clone()),
		..Default::default()
	});
	let host = ProductRuntimeHost::new_compat_with_pairing(platform, spawner)
		.1
		.session()
		.clone();
	let installed = SessionInfo { sso: None, ..session_to_look_up() };
	let blob = encode_persisted_session(&installed);
	block_on(storage.write_core_storage(CoreStorageKey::AuthSession, blob)).unwrap();
	let (activated, spawned) = spawned_while(&tasks, || {
		let activation = std::thread::spawn({
			let host = host.clone();
			move || block_on(host.activate_stored_session())
		});
		finished(activation, "the activation ends without running a task")
	});
	activated.expect("the stored session activates");
	let Ok([lookup]) = <[_; 1]>::try_from(spawned) else {
		panic!("the activation spawns its lookup and nothing else");
	};
	let (lookup, spawned) = spawned_while(&tasks, || poll_once(lookup));
	let lookup = lookup.expect("the lookup waits on dotNS");
	let Ok([read]) = <[_; 1]>::try_from(spawned) else {
		panic!("the lookup spawns its dotNS read and nothing else");
	};

	let service = Arc::downgrade(&host);
	drop(host);
	let dropped = service.upgrade().is_none();
	let lookup = poll_once(lookup);
	let read = poll_once(read);

	assert_eq!((dropped, lookup.is_none(), read.is_none()), (true, true, true));
}

/// Storing the usernames a lookup found can fail. The session stays selected
/// under the usernames found, and the slot keeps the blob it held, whose
/// usernames the next start looks up again.
#[test]
fn a_failed_write_of_the_named_session_keeps_it_selected() {
	let installed = unnamed_sso_session_info();
	let named = named(&installed);
	let blob = encode_persisted_session(&installed);
	let storage = Arc::new(CleanupStorage::default());
	let host = host_with_session(&storage, offline(), &installed);
	*storage.write_failure.lock().unwrap() = Some(CoreStorageKey::AuthSession);

	block_on(host.name_session(
		&installed,
		named.clone(),
		Some(blob.clone()),
		host.session_epoch(),
	));

	let stored = block_on(storage.read_core_storage(CoreStorageKey::AuthSession)).unwrap();
	assert_eq!((host.session_state.current(), stored), (Some(named), Some(blob)));
}

fn stored_session_host(
	storage: Arc<CleanupStorage>,
) -> (Arc<StubPlatform>, Arc<SsoRequestService>) {
	let platform =
		Arc::new(StubPlatform { core_storage_override: Some(storage), ..Default::default() });
	let (_, pairing) =
		ProductRuntimeHost::new_compat_with_pairing(platform.clone(), Spawner::for_test());
	(platform, pairing.session().clone())
}

/// The stored times of `session`, paired `age` seconds ago.
fn stored_times(session: &SessionInfo, age: u64) -> Vec<u8> {
	SessionTimes::paired(
		session.sso.as_ref().expect("fixture carries an SSO session"),
		current_unix_secs() - age,
	)
	.to_stored()
}

/// The fixture session under a pairing of its own.
fn other_pairing() -> SessionInfo {
	let mut session = sso_session_info();
	session.sso.as_mut().unwrap().ss_public_key = [0xEE; 32];
	session
}

#[test]
fn a_stored_session_past_its_lifetime_is_cleared_with_its_grants() {
	for (age, kept) in [(SESSION_LIFETIME_SECS - 60, true), (SESSION_LIFETIME_SECS, false)] {
		let storage = Arc::new(CleanupStorage::default());
		let (platform, host) = stored_session_host(storage.clone());
		let session = sso_session_info();
		let sso = session.sso.as_ref().unwrap();
		// Keys changed just now, so restoring the kept session starts no key
		// change that would write to the storage this test compares.
		let now = current_unix_secs();
		let times = SessionTimes::paired(sso, now - age).rotated(sso, now).to_stored();
		let stored = BTreeMap::from([
			(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&session)),
			(CoreStorageKey::SessionTimes.encode(), times),
			(CoreStorageKey::AutoSigningKeys.encode(), Vec::<()>::new().encode()),
			(
				CoreStorageKey::AllowanceKeys { session_id: allowances::session_storage_id(sso) }
					.encode(),
				vec![0x02],
			),
		]);
		*storage.values.lock().unwrap() = stored.clone();

		let restored = block_on(host.activate_stored_session());

		let expected = if kept {
			(
				Ok(()),
				Some(session.clone()),
				stored,
				Some(AuthState::Connected(Box::new(SsoRequestService::session_ui_info(&session)))),
			)
		} else {
			(
				Err("stored auth session expired".to_string()),
				None,
				BTreeMap::new(),
				Some(AuthState::Disconnected),
			)
		};
		assert_eq!(
			(
				restored,
				host.session_state.current(),
				storage.session_values(),
				platform.auth_states.lock().unwrap().last().cloned(),
			),
			expected
		);
	}
}

#[test]
fn a_session_stored_before_times_were_kept_stays_signed_in_and_starts_its_lifetime() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let session = sso_session_info();
	let sso = session.sso.as_ref().unwrap();
	let blob = encode_persisted_session(&session);
	storage
		.values
		.lock()
		.unwrap()
		.insert(CoreStorageKey::AuthSession.encode(), blob.clone());
	let first_seen = current_unix_secs();

	block_on(host.activate_stored_session()).unwrap();

	let values = storage.session_values();
	let StoredSessionTimes::Current(times) = SessionTimes::from_stored(
		values.get(&CoreStorageKey::SessionTimes.encode()).map(Vec::as_slice),
		sso,
	) else {
		panic!("restoring a session without times records them");
	};
	assert_eq!(
		(
			host.session_state.current(),
			values.get(&CoreStorageKey::AuthSession.encode()),
			times.is_expired(first_seen + SESSION_LIFETIME_SECS - 60),
			times.is_expired(first_seen + SESSION_LIFETIME_SECS),
		),
		(Some(session.clone()), Some(&blob), false, true),
		"the restore leaves the session blob as it was, and the lifetime starts when the session is first seen"
	);
}

#[test]
fn times_a_newer_core_wrote_are_left_alone_and_never_end_the_session() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let session = sso_session_info();
	let mut newer = stored_times(&session, SESSION_LIFETIME_SECS);
	newer[0] = 1;
	let stored = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&session)),
		(CoreStorageKey::SessionTimes.encode(), newer),
	]);
	*storage.values.lock().unwrap() = stored.clone();

	let restored = block_on(host.activate_stored_session());

	assert_eq!(
		(restored, host.session_state.current(), storage.session_values()),
		(Ok(()), Some(session), stored)
	);
}

#[test]
fn an_expired_restore_leaves_a_session_another_tab_committed_meanwhile() {
	for other_tab_wrote_times in [false, true] {
		let storage = Arc::new(CleanupStorage::default());
		let (_, host) = stored_session_host(storage.clone());
		let expired = sso_session_info();
		let committed = other_pairing();
		*storage.values.lock().unwrap() = BTreeMap::from([
			(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&expired)),
			(CoreStorageKey::SessionTimes.encode(), stored_times(&expired, SESSION_LIFETIME_SECS)),
		]);
		let (_, release) = storage.pause_activation_between_its_reads();
		let mut restore = Box::pin(host.activate_stored_session());
		assert!(restore.as_mut().now_or_never().is_none());
		storage
			.values
			.lock()
			.unwrap()
			.insert(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&committed));
		if other_tab_wrote_times {
			storage
				.values
				.lock()
				.unwrap()
				.insert(CoreStorageKey::SessionTimes.encode(), stored_times(&committed, 0));
		}
		let expected = storage.session_values();
		release.send(()).unwrap();

		assert_eq!(
			(block_on(restore), storage.session_values()),
			(Err("stored auth session changed during activation".to_string()), expected),
			"an expired restore must not delete or rewrite a session another tab committed meanwhile"
		);
	}
}

#[test]
fn a_failed_times_delete_does_not_hold_back_the_session_deletion() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let signed_out = sso_session_info();
	block_on(host.set_connected_session_for_tests(signed_out.clone()));
	*storage.values.lock().unwrap() = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&signed_out)),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&signed_out, 0)),
	]);
	*storage.failure.lock().unwrap() = Some(CoreStorageKey::SessionTimes);
	block_on(host.clear_disconnected_session(true, None));
	let committed = other_pairing();
	storage
		.values
		.lock()
		.unwrap()
		.insert(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&committed));

	let restored = block_on(host.activate_stored_session());

	assert_eq!(
		(
			restored,
			host.session_state.current(),
			storage
				.values
				.lock()
				.unwrap()
				.get(&CoreStorageKey::AuthSession.encode())
				.cloned(),
		),
		(Ok(()), Some(committed.clone()), Some(encode_persisted_session(&committed))),
		"a session committed after sign-out must survive the next reconcile"
	);
}

#[test]
fn restoring_a_session_deletes_the_pairing_device_identity_left_beside_it() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let session = sso_session_info();
	for (key, value) in [
		(CoreStorageKey::AuthSession, encode_persisted_session(&session)),
		(CoreStorageKey::PairingDeviceIdentity, vec![0x03]),
	] {
		storage.values.lock().unwrap().insert(key.encode(), value);
	}

	block_on(host.activate_stored_session()).unwrap();

	assert!(
		!storage
			.values
			.lock()
			.unwrap()
			.contains_key(&CoreStorageKey::PairingDeviceIdentity.encode()),
		"the pairing identity is a second copy of the session keys"
	);
}

#[test]
fn an_expired_restore_leaves_a_session_committed_while_it_reads_the_times() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let expired = sso_session_info();
	let committed = other_pairing();
	*storage.values.lock().unwrap() = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&expired)),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&expired, SESSION_LIFETIME_SECS)),
	]);
	let (started, resume) = oneshot::channel();
	let (release, resumed) = oneshot::channel();
	*storage.read_pause.lock().unwrap() =
		Some(ReadPause { key: CoreStorageKey::SessionTimes, skip: 0, started, resume: resumed });
	let mut restore = Box::pin(host.activate_stored_session());
	assert!(restore.as_mut().now_or_never().is_none());
	block_on(resume).unwrap();
	storage
		.values
		.lock()
		.unwrap()
		.insert(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&committed));
	let expected = storage.session_values();
	release.send(()).unwrap();

	assert_eq!(
		(block_on(restore), storage.session_values()),
		(Err("stored auth session changed during activation".to_string()), expected),
		"the expiry check must confirm the session slot after reading the times it acts on"
	);
}

#[test]
fn signing_out_keeps_the_times_of_a_session_committed_after_its_deletion() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let signed_out = sso_session_info();
	block_on(host.set_connected_session_for_tests(signed_out.clone()));
	*storage.values.lock().unwrap() = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&signed_out)),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&signed_out, 0)),
	]);
	let committed = other_pairing();
	let committed_values = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&committed)),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&committed, 0)),
	]);
	*storage.write_after_clear.lock().unwrap() =
		Some((CoreStorageKey::AuthSession, committed_values.clone()));

	block_on(host.clear_disconnected_session(true, None));

	assert_eq!(
		storage.session_values(),
		committed_values,
		"a sign-out must delete its session's times before the session, not those of a later one"
	);
}

#[test]
fn a_failed_read_or_write_of_the_times_never_ends_the_session() {
	let session = sso_session_info();
	let blob = encode_persisted_session(&session);
	let expired = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), blob.clone()),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&session, SESSION_LIFETIME_SECS)),
	]);
	let without_times = BTreeMap::from([(CoreStorageKey::AuthSession.encode(), blob)]);
	let fail_reads: fn(&CleanupStorage) =
		|storage| *storage.read_failure.lock().unwrap() = Some(CoreStorageKey::SessionTimes);
	let fail_writes: fn(&CleanupStorage) =
		|storage| *storage.write_failure.lock().unwrap() = Some(CoreStorageKey::SessionTimes);
	for (stored, fail) in [(expired, fail_reads), (without_times, fail_writes)] {
		let storage = Arc::new(CleanupStorage::default());
		let (_, host) = stored_session_host(storage.clone());
		*storage.values.lock().unwrap() = stored.clone();
		fail(&storage);

		let restored = block_on(host.activate_stored_session());

		assert_eq!(
			(restored, host.session_state.current(), storage.session_values()),
			(Ok(()), Some(session.clone()), stored),
			"storage that cannot say how old a session is must leave it signed in"
		);
	}
}

#[test]
fn a_failed_session_delete_keeps_its_times() {
	let storage = Arc::new(CleanupStorage::default());
	let (_, host) = stored_session_host(storage.clone());
	let signed_out = sso_session_info();
	block_on(host.set_connected_session_for_tests(signed_out.clone()));
	let stored = BTreeMap::from([
		(CoreStorageKey::AuthSession.encode(), encode_persisted_session(&signed_out)),
		(CoreStorageKey::SessionTimes.encode(), stored_times(&signed_out, SESSION_LIFETIME_SECS)),
	]);
	*storage.values.lock().unwrap() = stored.clone();
	*storage.failure.lock().unwrap() = Some(CoreStorageKey::AuthSession);

	block_on(host.clear_disconnected_session(true, None));

	assert_eq!(
		storage.session_values(),
		stored,
		"a session that outlives its deletion must keep its times, or its next restore starts \
		 a fresh lifetime"
	);
}
