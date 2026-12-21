use std::{
	sync::{Mutex, mpsc},
	thread,
	time::Duration,
};

use super::*;
use CoreRemoteConfig::*;
use CoreRemoteConfigValue::{Bool, Number, Text};

const UPDATE_URL: &str = "https://example.org/mine";

/// The Firebase value and the override of each of `keys`, in that order.
fn values(
	store: &CoreRemoteConfigStore,
	keys: &[CoreRemoteConfig],
) -> Vec<(Option<CoreRemoteConfigValue>, Option<CoreRemoteConfigValue>)> {
	let states = store.states();
	let state_of = |key: &CoreRemoteConfig| states.iter().find(|state| state.key == *key);
	keys.iter()
		.filter_map(state_of)
		.map(|state| (state.remote.clone(), state.overridden.clone()))
		.collect()
}

#[derive(Default)]
struct Storage {
	bytes: Mutex<Option<Vec<u8>>>,
	failure: Mutex<Option<&'static str>>,
	pause_clear: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Storage {
	fn check(&self, key: &[u8], operation: &str) -> Result<(), HostRejection> {
		assert_eq!(key, [21], "only the Remote Config slot belongs to these edits");
		if *self.failure.lock().unwrap() == Some(operation) {
			return Err(HostRejection::Rejected { reason: operation.to_owned() });
		}
		Ok(())
	}

	fn stored(&self) -> Vec<(String, String)> {
		let bytes = self.bytes.lock().unwrap();
		let Some(bytes) = bytes.as_deref() else { return vec![] };
		let persisted = BTreeMap::<String, String>::decode_all(&mut &bytes[..]).unwrap();
		assert!(!persisted.is_empty(), "the last reset must delete the slot");
		persisted.into_iter().collect()
	}
}

impl NativeCoreStorage for Storage {
	fn read(&self, key: Vec<u8>) -> Result<Option<Vec<u8>>, HostRejection> {
		self.check(&key, "read")?;
		Ok(self.bytes.lock().unwrap().clone())
	}

	fn write(&self, key: Vec<u8>, value: Vec<u8>) -> Result<(), HostRejection> {
		self.check(&key, "write")?;
		*self.bytes.lock().unwrap() = Some(value);
		Ok(())
	}

	fn clear(&self, key: Vec<u8>) -> Result<(), HostRejection> {
		self.check(&key, "clear")?;
		if let Some((pause, released)) = self.pause_clear.lock().unwrap().take() {
			pause.send(()).unwrap();
			released.recv_timeout(Duration::from_secs(5)).unwrap();
		}
		*self.bytes.lock().unwrap() = None;
		Ok(())
	}
}

#[test]
fn the_list_follows_the_reset_value_even_while_an_override_wins() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	let refresh = |raw| store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, raw)]);
	refresh("120");
	let mut changes = store.changes.subscribe();
	let mut changed = || {
		let changed = changes.has_changed().unwrap();
		changes.borrow_and_update();
		changed
	};

	store.set_override(key, Number(150)).unwrap();
	let edit = changed();
	store.set_override(key, Number(150)).unwrap();
	let duplicate = changed();
	refresh("135");
	let behind_override = (changed(), store.value(key));
	store.set_override(key, Number(135)).unwrap();
	let reset = (changed(), store.value(key));
	refresh("invalid");
	let cleared = changed();
	refresh("0");
	let explicit_default = changed();

	assert_eq!(
		(edit, duplicate, behind_override, reset, cleared, explicit_default),
		(true, false, (true, Number(150)), (true, Number(135)), true, true)
	);
}

#[test]
fn an_unrelated_firebase_change_does_not_refresh_the_list() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	let changes = store.changes.subscribe();

	store.set_remote_values(vec![
		CoreRemoteConfigRawValue::new(key, "0120"),
		CoreRemoteConfigRawValue { name: "unknown".to_owned(), raw: "1".to_owned() },
	]);

	assert!(!changes.has_changed().unwrap(), "the known number still reads 120");
}

#[test]
fn a_native_list_can_read_after_a_change_and_unsubscribe() {
	struct List {
		store: Arc<CoreRemoteConfigStore>,
		updates: mpsc::Sender<CoreRemoteConfigValue>,
	}

	impl NativeRemoteConfigObserver for List {
		fn on_change(&self) {
			self.updates.send(self.store.value(AppUpdateMinimumBuildIos)).unwrap();
		}
	}

	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let (updates, received) = mpsc::channel();
	let list = Arc::new(List { store: store.clone(), updates });
	let subscription = store.observe_changes(list).unwrap();
	let deadline = Duration::from_secs(5);

	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "135")]);
	let update = received.recv_timeout(deadline);
	subscription.cancel();

	assert_eq!(
		(update, received.recv_timeout(deadline)),
		(Ok(Number(135)), Err(mpsc::RecvTimeoutError::Disconnected))
	);
}

#[test]
fn a_factory_reset_removes_only_overrides_even_after_reopening() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	let original = store.states();
	store.set_override(key, Number(135)).unwrap();
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(IssueProxyApiKey, Text("local".to_owned())).unwrap();
	let mut changes = store.changes.subscribe();

	store.clear_overrides().unwrap();

	assert!(changes.has_changed().unwrap(), "the open list must show the restored values");
	changes.borrow_and_update();
	assert_eq!(store.states(), original);
	store.clear_overrides().unwrap();
	assert!(!changes.has_changed().unwrap(), "a second reset changes no keys");
	drop(store);

	let reopened = CoreRemoteConfigStore::open(Some(storage.clone()));
	assert_eq!(reopened.states(), CoreRemoteConfigStore::open(None).states());
	assert_eq!(storage.stored(), vec![]);
}

#[test]
fn a_failed_reset_keeps_all_overrides_and_does_not_notify_readers() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(AppUpdateMinimumBuildIos, Number(135)).unwrap();
	let before = (store.states(), storage.stored());
	let changes = store.changes.subscribe();
	*storage.failure.lock().unwrap() = Some("clear");

	let result = store.clear_overrides();

	std::assert_matches!(result, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	assert_eq!((store.states(), storage.stored()), before);
	assert!(!changes.has_changed().unwrap(), "a failed reset must leave the list alone");
}

/// A tester's edit has to hold across launches for every type of value,
/// while a Firebase value is only as fresh as the launch that forwarded it.
#[test]
fn an_override_survives_a_restart_and_a_firebase_value_does_not() {
	let keys = [MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos];
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();
	store.set_override(AppUpdateUrlIos, Text(UPDATE_URL.to_owned())).unwrap();
	let before_restart = values(&store, &keys);
	drop(store);

	let reopened = CoreRemoteConfigStore::open(Some(storage.clone()));

	assert_eq!(
		(before_restart, values(&reopened, &keys), reopened.value(AppUpdateMinimumBuildIos)),
		(
			vec![
				(None, Some(Bool(true))),
				(Some(Number(7)), Some(Number(9000))),
				(None, Some(Text(UPDATE_URL.to_owned()))),
			],
			vec![
				(None, Some(Bool(true))),
				(None, Some(Number(9000))),
				(None, Some(Text(UPDATE_URL.to_owned()))),
			],
			Number(9000),
		)
	);
}

/// An override left in storage after the edit went back would pin the
/// key at the next launch, when Firebase may say something else.
#[test]
fn an_edit_back_to_the_firebase_value_removes_the_stored_override() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();
	let after_override = storage.stored();

	store.set_override(AppUpdateMinimumBuildIos, Number(7)).unwrap();

	assert_eq!(
		(after_override, storage.stored(), values(&store, &[AppUpdateMinimumBuildIos])),
		(
			vec![("app_update_minimum_build_ios".to_owned(), "9000".to_owned())],
			vec![],
			vec![(Some(Number(7)), None)],
		)
	);
}

/// A tester changes a value more than once, and the next launch has to read
/// the last one.
#[test]
fn a_second_edit_of_a_key_replaces_its_stored_override() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();

	let second = store.set_override(AppUpdateMinimumBuildIos, Number(9001));

	assert_eq!(
		(second, storage.stored(), store.value(AppUpdateMinimumBuildIos)),
		(
			Ok(()),
			vec![("app_update_minimum_build_ios".to_owned(), "9001".to_owned())],
			Number(9001)
		)
	);
}

/// Neither a reader nor a Firebase refresh may pass an edit between the
/// decision to remove an override and the commit that removes it.
#[test]
fn reads_and_refreshes_wait_for_an_override_to_commit() {
	let key = AppUpdateMinimumBuildIos;
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	store.set_override(key, Number(135)).unwrap();

	let (pause, paused) = mpsc::channel();
	let (release, released) = mpsc::channel();
	let deadline = Duration::from_secs(5);
	*storage.pause_clear.lock().unwrap() = Some((pause, released));

	let (start, started) = mpsc::channel();
	let (finish, finished) = mpsc::channel();
	let early = thread::scope(|scope| {
		scope.spawn(|| store.set_override(key, Number(120)).unwrap());
		paused.recv_timeout(deadline).unwrap();
		scope.spawn(|| {
			start.send(()).unwrap();
			store.value(key);
			finish.send("read").unwrap();
		});
		scope.spawn(|| {
			start.send(()).unwrap();
			store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "150")]);
			finish.send("refresh").unwrap();
		});
		started.recv_timeout(deadline).unwrap();
		started.recv_timeout(deadline).unwrap();
		let early = finished.recv_timeout(Duration::from_millis(100)).ok();
		release.send(()).unwrap();
		early
	});

	assert_eq!((early, store.value(key), storage.stored()), (None, Number(150), vec![]));
}

#[test]
fn a_build_without_a_debug_menu_rejects_edits_and_resets() {
	let store = CoreRemoteConfigStore::open(None);
	assert_eq!(store.clear_overrides(), Err(NativeRemoteConfigOverrideError::NotAccepted));
	let refused = store.set_override(MaterialsEnabled, Bool(true));

	assert_eq!(
		(
			refused,
			values(&store, &[MaterialsEnabled, AppUpdateMinimumBuildIos]),
			store.value(AppUpdateMinimumBuildIos),
		),
		(Err(NativeRemoteConfigOverrideError::NotAccepted), vec![(None, None); 2], Number(0))
	);
}

#[test]
fn an_override_of_another_type_is_refused_and_not_stored() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));

	let refused = store.set_override(AppUpdateMinimumBuildIos, Text("9000".to_owned()));

	assert_eq!(
		(refused, storage.stored(), store.value(AppUpdateMinimumBuildIos)),
		(Err(NativeRemoteConfigOverrideError::WrongType), vec![], Number(0))
	);
}

/// Removing a key from the core, or changing its type, must not cost the app
/// that still holds its override the other overrides it stored.
#[test]
fn a_stored_override_the_core_can_no_longer_read_is_passed_over() {
	let storage = Arc::new(Storage::default());
	let stored = BTreeMap::from([
		("retired_key", "true"),
		("app_update_minimum_build_ios", "soon"),
		("app_update_url_ios", UPDATE_URL),
	]);
	*storage.bytes.lock().unwrap() = Some(stored.encode());

	let reopened = CoreRemoteConfigStore::open(Some(storage.clone()));

	let overridden: Vec<(String, CoreRemoteConfigValue)> = reopened
		.states()
		.into_iter()
		.filter_map(|state| Some((state.name, state.overridden?)))
		.collect();
	assert_eq!(overridden, vec![("app_update_url_ios".to_owned(), Text(UPDATE_URL.to_owned()))]);
}

#[test]
fn a_failed_write_leaves_the_key_as_it_read() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	*storage.failure.lock().unwrap() = Some("write");
	let changes = store.changes.subscribe();
	let refused = store.set_override(MaterialsEnabled, Bool(true));

	assert!(!changes.has_changed().unwrap(), "a failed save leaves the list unchanged");
	std::assert_matches!(refused, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	assert_eq!(
		(values(&store, &[MaterialsEnabled]), store.value(MaterialsEnabled)),
		(vec![(None, None)], Bool(false))
	);
}

#[test]
fn a_failed_read_preserves_the_saved_slot_and_allows_firebase_and_defaults() {
	let storage = Arc::new(Storage::default());
	let key = AppUpdateMinimumBuildIos;
	let open = || CoreRemoteConfigStore::open(Some(storage.clone()));
	open().set_override(key, Number(135)).unwrap();
	*storage.failure.lock().unwrap() = Some("read");
	let store = open();
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	let edit = store.set_override(MaterialsEnabled, Bool(true));
	std::assert_matches!(edit, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	*storage.failure.lock().unwrap() = None;
	let restarted = open();
	restarted.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "150")]);
	assert_eq!(
		(store.value(key), store.value(MaterialsEnabled), restarted.value(key)),
		(Number(120), Bool(false), Number(135))
	);
}

#[test]
fn a_corrupt_payload_does_not_prevent_startup_or_the_next_edit() {
	let storage = Arc::new(Storage::default());
	*storage.bytes.lock().unwrap() = Some(vec![0, 1]);
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(MaterialsEnabled, "true")]);
	assert_eq!(store.value(MaterialsEnabled), Bool(true));
	store.set_override(AppUpdateMinimumBuildIos, Number(135)).unwrap();
	let restarted = CoreRemoteConfigStore::open(Some(storage));
	assert_eq!(restarted.value(AppUpdateMinimumBuildIos), Number(135));
}
