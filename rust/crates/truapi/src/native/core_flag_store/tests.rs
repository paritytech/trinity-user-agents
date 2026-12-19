use super::*;
use crate::native::tests::native_flag_store_in;

/// Each flag's Firebase value and override, in declaration order.
fn values(store: &CoreFlagStore) -> Vec<(Option<bool>, Option<bool>)> {
	store
		.flags()
		.into_iter()
		.map(|state| (state.remote_enabled, state.override_enabled))
		.collect()
}

/// A developer's toggle has to hold across launches, while a Firebase value
/// is only as fresh as the launch that forwarded it.
#[test]
fn an_override_survives_a_restart_and_a_firebase_value_does_not() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_flag_store_in(directory.path());
	store.set_remote_flags(vec![RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);
	store.set_flag_override(CoreFlag::QuickjsEnabled, true).unwrap();
	let before_restart = (values(&store), store.flag(CoreFlag::QuickjsEnabled));
	drop(store);

	let reopened = native_flag_store_in(directory.path());

	assert_eq!(
		(before_restart, values(&reopened), reopened.flag(CoreFlag::QuickjsEnabled)),
		(
			(vec![(Some(true), None), (None, Some(true)), (None, None)], true),
			vec![(None, None), (None, Some(true)), (None, None)],
			true,
		)
	);
}

/// An override left in the database after the toggle went back would pin the
/// flag at the next launch, when Firebase may say something else.
#[test]
fn a_toggle_back_to_the_firebase_value_removes_the_stored_override() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_flag_store_in(directory.path());
	store.set_remote_flags(vec![RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);
	store.set_flag_override(CoreFlag::MaterialsEnabled, false).unwrap();

	store.set_flag_override(CoreFlag::MaterialsEnabled, true).unwrap();
	let after_toggle = values(&store);
	drop(store);

	assert_eq!(
		(after_toggle, values(&native_flag_store_in(directory.path()))),
		(
			vec![(Some(true), None), (None, None), (None, None)],
			vec![(None, None), (None, None), (None, None)],
		)
	);
}

/// A release build shares its database with the debug build it replaced, so
/// an override stored by one must not reach users of the other.
#[test]
fn a_build_without_a_debug_menu_ignores_stored_overrides_and_takes_none() {
	let directory = tempfile::tempdir().unwrap();
	native_flag_store_in(directory.path())
		.set_flag_override(CoreFlag::QuickjsEnabled, true)
		.unwrap();

	let store = CoreFlagStore::open(
		directory.path().to_string_lossy().into_owned(),
		FlagOverrides::Ignored,
	)
	.expect("a build without a debug menu opens the database a debug build wrote");
	let refused = store.set_flag_override(CoreFlag::MaterialsEnabled, true);

	assert_eq!(
		(refused, values(&store), store.flag(CoreFlag::QuickjsEnabled)),
		(Err(NativeFlagOverrideError::Ignored), vec![(None, None); 3], false)
	);
}

/// Removing a flag from the core must not stop the app that still holds its
/// override from launching.
#[test]
fn an_override_of_a_flag_the_core_no_longer_declares_is_passed_over() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_flag_store_in(directory.path());
	futures::executor::block_on(store.db.write(|transaction| {
		transaction
			.execute(STORE_OVERRIDE, named_params! { ":key": "retired_flag", ":enabled": true })?;
		Ok(())
	}))
	.unwrap();
	drop(store);

	assert_eq!(values(&native_flag_store_in(directory.path())), vec![(None, None); 3]);
}

/// A toggle the database refused must not read as taken: the switch would
/// show a value the next launch drops.
#[test]
fn an_override_the_database_refuses_leaves_the_flag_as_it_read() {
	let directory = tempfile::tempdir().unwrap();
	let store = native_flag_store_in(directory.path());
	futures::executor::block_on(store.db.write(|transaction| {
		transaction.execute_batch(
			r#"
			CREATE TRIGGER refuse_overrides
			BEFORE INSERT ON core_flag_override
			BEGIN SELECT RAISE(ABORT, 'refused'); END
			"#,
		)?;
		Ok(())
	}))
	.unwrap();

	let refused = store.set_flag_override(CoreFlag::MaterialsEnabled, true);

	std::assert_matches!(refused, Err(NativeFlagOverrideError::NotStored { .. }));
	assert_eq!(
		(values(&store), store.flag(CoreFlag::MaterialsEnabled)),
		(vec![(None, None); 3], false)
	);
}

/// A wrong directory must stop the host at launch, not surface later as a
/// runtime that cannot start or durable work that cannot be recorded.
#[test]
fn a_missing_directory_fails_the_open_and_names_itself() {
	let directory = tempfile::tempdir().unwrap();
	let missing = directory.path().join("absent").to_string_lossy().into_owned();

	let Err(NativeCoreDatabaseError::Unavailable { reason }) =
		CoreFlagStore::open(missing.clone(), FlagOverrides::Accepted)
	else {
		panic!("a store opened in a directory that does not exist");
	};

	assert!(
		reason.starts_with(&missing),
		"the host reads which directory failed from the reason, which was: {reason}"
	);
}
