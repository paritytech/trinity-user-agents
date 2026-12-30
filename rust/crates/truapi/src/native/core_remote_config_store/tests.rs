use std::{
	sync::{Mutex, mpsc},
	thread,
	time::Duration,
};

use super::*;
use CoreRemoteConfig::*;
use CoreRemoteConfigValue::{Bool, Number, Text};

const UPDATE_URL: &str = "https://example.org/mine";

#[derive(Default)]
struct Storage {
	bytes: Mutex<Option<Vec<u8>>>,
	failure: Mutex<Option<&'static str>>,
	pause_clear: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl Storage {
	fn check(&self, key: &[u8], operation: &str) -> Result<(), HostRejection> {
		assert_eq!(key, [22], "only the Remote Config slot belongs to these edits");
		if *self.failure.lock().unwrap() == Some(operation) {
			return Err(HostRejection::Rejected { reason: operation.to_owned() });
		}
		Ok(())
	}
}

impl HostSettingsStorage for Storage {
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
	let store = CoreRemoteConfigStore::open(Some(Arc::new(Storage::default())));
	let key = AppUpdateMinimumBuildIos;
	let refresh = |raw| store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, raw)]);
	refresh("120");
	let mut changes = store.changes.subscribe();
	let mut changed = || {
		let changed = changes.has_changed().unwrap();
		changes.borrow_and_update();
		changed
	};

	store.set_override(key, Number(0)).unwrap();
	let edit = changed();
	store.set_override(key, Number(0)).unwrap();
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
		(true, false, (true, Number(0)), (true, Number(135)), true, true)
	);
}

#[test]
fn an_unrelated_firebase_change_does_not_refresh_the_list() {
	let store = CoreRemoteConfigStore::open(None);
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

	let store = CoreRemoteConfigStore::open(None);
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
fn only_the_latest_overrides_survive_a_restart() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	store.set_override(key, Number(135)).unwrap();
	store.set_override(key, Number(150)).unwrap();
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(AppUpdateUrlIos, Text(" local ".to_owned())).unwrap();
	drop(store);

	let reopened = CoreRemoteConfigStore::open(Some(storage));
	let states = reopened.states();
	assert!(
		states.iter().all(|state| state.remote.is_none()),
		"Firebase supplies fresh values at launch"
	);
	let keys = [MaterialsEnabled, key, AppUpdateUrlIos];
	assert_eq!(
		keys.map(|key| reopened.value(key)),
		[Bool(true), Number(150), Text(" local ".to_owned())]
	);
}

#[test]
fn editing_back_to_the_firebase_value_or_default_unpins_the_key() {
	let storage = Arc::new(Storage::default());
	let open = || CoreRemoteConfigStore::open(Some(storage.clone()));
	let store = open();
	let key = AppUpdateMinimumBuildIos;
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	let original = store.states();
	store.set_override(key, Number(135)).unwrap();
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();

	store.set_override(key, Number(120)).unwrap();
	assert_eq!(open().value(MaterialsEnabled), Bool(true));
	store.set_override(MaterialsEnabled, Bool(false)).unwrap();

	assert_eq!(store.states(), original);
	assert_eq!(*storage.bytes.lock().unwrap(), None);
}

#[test]
fn a_factory_reset_removes_only_overrides() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	let original = store.states();
	store.set_override(key, Number(135)).unwrap();
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	let mut changes = store.changes.subscribe();

	store.clear_overrides().unwrap();

	assert_eq!(store.states(), original);
	assert_eq!(*storage.bytes.lock().unwrap(), None);
	assert!(changes.has_changed().unwrap(), "the open list must show the restored values");
	changes.borrow_and_update();
	store.clear_overrides().unwrap();
	assert!(!changes.has_changed().unwrap(), "a second reset changes no keys");
}

#[test]
fn failed_edits_and_resets_leave_saved_and_live_values_unchanged() {
	let storage = Arc::new(Storage::default());
	let open = || CoreRemoteConfigStore::open(Some(storage.clone()));
	let store = open();
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	let before = store.states();
	let changes = store.changes.subscribe();

	*storage.failure.lock().unwrap() = Some("write");
	let edit = store.set_override(AppUpdateMinimumBuildIos, Number(135));
	std::assert_matches!(edit, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	assert_eq!(store.states(), before);

	*storage.failure.lock().unwrap() = Some("clear");
	std::assert_matches!(
		store.clear_overrides(),
		Err(NativeRemoteConfigOverrideError::NotStored { .. })
	);

	assert_eq!(store.states(), before);
	assert_eq!(open().states(), before);
	assert!(!changes.has_changed().unwrap(), "a failed save or reset must leave the list alone");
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

	assert_eq!((early, store.value(key)), (None, Number(150)));
}

#[test]
fn a_build_without_a_debug_menu_rejects_edits_and_resets() {
	let store = CoreRemoteConfigStore::open(None);
	assert_eq!(store.clear_overrides(), Err(NativeRemoteConfigOverrideError::NotAccepted));
	assert_eq!(
		store.set_override(MaterialsEnabled, Bool(true)),
		Err(NativeRemoteConfigOverrideError::NotAccepted)
	);
}

#[test]
fn an_override_of_another_type_is_refused_and_not_stored() {
	let storage = Arc::new(Storage::default());
	let store = CoreRemoteConfigStore::open(Some(storage.clone()));
	let key = AppUpdateMinimumBuildIos;
	let refused = store.set_override(key, Text("9000".to_owned()));

	assert_eq!(refused, Err(NativeRemoteConfigOverrideError::WrongType));
	assert_eq!(store.value(key), Number(0));
	assert_eq!(*storage.bytes.lock().unwrap(), None);
}

#[test]
fn a_stored_override_the_core_can_no_longer_read_is_passed_over() {
	let storage = Arc::new(Storage::default());
	let stored = BTreeMap::from([
		("retired_key", "true"),
		("app_update_minimum_build_ios", "soon"),
		("app_update_url_ios", UPDATE_URL),
	]);
	*storage.bytes.lock().unwrap() = Some(stored.encode());

	let reopened = CoreRemoteConfigStore::open(Some(storage));

	let overridden: Vec<(String, CoreRemoteConfigValue)> = reopened
		.states()
		.into_iter()
		.filter_map(|state| Some((state.name, state.overridden?)))
		.collect();
	assert_eq!(overridden, vec![("app_update_url_ios".to_owned(), Text(UPDATE_URL.to_owned()))]);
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
