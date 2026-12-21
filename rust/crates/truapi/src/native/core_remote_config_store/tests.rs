use std::{sync::mpsc, thread, time::Duration};

use super::*;
use crate::native::tests::native_remote_config_store_in;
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

fn database(store: &CoreRemoteConfigStore) -> &Db {
	store.db.as_ref().expect("the core database opens")
}

/// Every stored override, as its key and the string stored for it.
fn stored(store: &CoreRemoteConfigStore) -> Vec<(String, String)> {
	let rows = futures::executor::block_on(database(store).read(stored_overrides)).unwrap();
	let mut stored: Vec<(String, String)> =
		rows.into_iter().map(|row| (row.name, row.raw)).collect();
	stored.sort();
	stored
}

#[test]
fn the_list_follows_the_reset_value_even_while_an_override_wins() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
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
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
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

	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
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
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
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

	let reopened = native_remote_config_store_in(directory.path());
	assert_eq!(stored(&reopened), vec![]);
}

#[test]
fn a_failed_reset_keeps_all_overrides_and_does_not_notify_readers() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(AppUpdateMinimumBuildIos, Number(135)).unwrap();
	let before = (store.states(), stored(&store));
	let changes = store.changes.subscribe();
	futures::executor::block_on(database(&store).write(|transaction| {
		transaction.execute_batch(
			r#"
			CREATE TRIGGER refuse_reset
			AFTER DELETE ON core_remote_config_override
			BEGIN SELECT RAISE(ABORT, 'refused'); END
			"#,
		)?;
		Ok(())
	}))
	.unwrap();

	let result = store.clear_overrides();

	std::assert_matches!(result, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	assert_eq!((store.states(), stored(&store)), before);
	assert!(!changes.has_changed().unwrap(), "a failed reset must leave the list alone");
}

/// A tester's edit has to hold across launches for every type of value,
/// while a Firebase value is only as fresh as the launch that forwarded it.
#[test]
fn an_override_survives_a_restart_and_a_firebase_value_does_not() {
	let keys = [MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos];
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	store.set_override(MaterialsEnabled, Bool(true)).unwrap();
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();
	store.set_override(AppUpdateUrlIos, Text(UPDATE_URL.to_owned())).unwrap();
	let before_restart = values(&store, &keys);
	drop(store);

	let reopened = native_remote_config_store_in(directory.path());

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

/// An override left in the database after the edit went back would pin the
/// key at the next launch, when Firebase may say something else.
#[test]
fn an_edit_back_to_the_firebase_value_removes_the_stored_override() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();
	let after_override = stored(&store);

	store.set_override(AppUpdateMinimumBuildIos, Number(7)).unwrap();

	assert_eq!(
		(after_override, stored(&store), values(&store, &[AppUpdateMinimumBuildIos])),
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
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	store.set_override(AppUpdateMinimumBuildIos, Number(9000)).unwrap();

	let second = store.set_override(AppUpdateMinimumBuildIos, Number(9001));

	assert_eq!(
		(second, stored(&store), store.value(AppUpdateMinimumBuildIos)),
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
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(key, "120")]);
	store.set_override(key, Number(135)).unwrap();

	let (arm, armed) = mpsc::channel();
	let (pause, paused) = mpsc::channel();
	let (release, released) = mpsc::channel();
	let deadline = Duration::from_secs(5);
	futures::executor::block_on(database(&store).write(move |transaction| {
		transaction.commit_hook(Some(move || {
			if armed.try_recv().is_ok() {
				pause.send(()).unwrap();
				return released.recv_timeout(deadline).is_err();
			}
			false
		}))?;
		Ok(())
	}))
	.unwrap();
	arm.send(()).unwrap();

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

	assert_eq!((early, store.value(key), stored(&store)), (None, Number(150), vec![]));
}

/// A release build shares its database with the debug build it replaced, so
/// an override stored by one must not reach users of the other.
#[test]
fn a_build_without_a_debug_menu_ignores_stored_overrides_and_takes_none() {
	let directory = tempfile::tempdir().unwrap();
	native_remote_config_store_in(directory.path())
		.set_override(AppUpdateMinimumBuildIos, Number(9000))
		.unwrap();

	let store = CoreRemoteConfigStore::open(
		directory.path().to_string_lossy().into_owned(),
		CoreRemoteConfigOverrides::Ignored,
	);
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

/// A debug menu builds the value from the row it shows, so a value of
/// another type is a bug there. It must not reach the database, where the
/// next launch would find a row its key cannot read.
#[test]
fn an_override_of_another_type_is_refused_and_not_stored() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());

	let refused = store.set_override(AppUpdateMinimumBuildIos, Text("9000".to_owned()));

	assert_eq!(
		(refused, stored(&store), store.value(AppUpdateMinimumBuildIos)),
		(Err(NativeRemoteConfigOverrideError::WrongType), vec![], Number(0))
	);
}

/// Removing a key from the core, or changing its type, must not cost the app
/// that still holds its override the other overrides it stored.
#[test]
fn a_stored_override_the_core_can_no_longer_read_is_passed_over() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	futures::executor::block_on(database(&store).write(|transaction| {
		let rows = [
			("retired_key", "true"),
			("app_update_minimum_build_ios", "soon"),
			("app_update_url_ios", UPDATE_URL),
		];
		for (name, value) in rows {
			transaction.execute(STORE_OVERRIDE, named_params! { ":name": name, ":value": value })?;
		}
		Ok(())
	}))
	.unwrap();
	drop(store);

	let reopened = native_remote_config_store_in(directory.path());

	let overridden: Vec<(String, CoreRemoteConfigValue)> = reopened
		.states()
		.into_iter()
		.filter_map(|state| Some((state.name, state.overridden?)))
		.collect();
	assert_eq!(overridden, vec![("app_update_url_ios".to_owned(), Text(UPDATE_URL.to_owned()))]);
}

/// An edit the database refused must not read as taken: the row would show a
/// value the next launch drops.
#[test]
fn an_override_the_database_refuses_leaves_the_key_as_it_read() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_remote_config_store_in(directory.path());
	futures::executor::block_on(database(&store).write(|transaction| {
		transaction.execute_batch(
			r#"
			CREATE TRIGGER refuse_overrides
			BEFORE INSERT ON core_remote_config_override
			BEGIN SELECT RAISE(ABORT, 'refused'); END
			"#,
		)?;
		Ok(())
	}))
	.unwrap();

	let changes = store.changes.subscribe();
	let refused = store.set_override(MaterialsEnabled, Bool(true));

	assert!(!changes.has_changed().unwrap(), "a failed save leaves the list unchanged");
	std::assert_matches!(refused, Err(NativeRemoteConfigOverrideError::NotStored { .. }));
	assert_eq!(
		(values(&store, &[MaterialsEnabled]), store.value(MaterialsEnabled)),
		(vec![(None, None)], Bool(false))
	);
}

/// The apps read every Remote Config key from the store, the chain list and
/// the update prompt among them. A database that does not open must cost them
/// the overrides, not the values Firebase holds.
#[test]
fn a_store_without_a_database_still_reads_firebase_and_names_the_directory() {
	let directory = tempfile::tempdir().unwrap();
	let missing = directory.path().join("absent").to_string_lossy().into_owned();
	let store = CoreRemoteConfigStore::open(missing.clone(), CoreRemoteConfigOverrides::Accepted);
	store.set_remote_values(vec![CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);

	let refused = store.set_override(AppUpdateMinimumBuildIos, Number(9000));

	let Err(NativeRemoteConfigOverrideError::NotStored { reason }) = refused else {
		panic!("a store without a database took an override: {refused:?}");
	};
	assert!(
		reason.contains(&missing),
		"the host reads which directory failed from the reason, which was: {reason}"
	);
	assert_eq!(
		(values(&store, &[AppUpdateMinimumBuildIos]), store.value(AppUpdateMinimumBuildIos)),
		(vec![(Some(Number(7)), None)], Number(7))
	);
}
