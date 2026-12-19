use super::*;

fn state(
	flag: CoreFlag,
	key: &str,
	remote_enabled: Option<bool>,
	override_enabled: Option<bool>,
	enabled: bool,
) -> CoreFlagState {
	CoreFlagState { flag, key: key.to_owned(), remote_enabled, override_enabled, enabled }
}

/// The keys are the contract with Remote Config: Firebase and the debug menus
/// name a flag by them, so a renamed variant is a different switch.
#[test]
fn every_flag_starts_off_under_its_snake_case_key() {
	let flags = CoreFlags::default();

	assert_eq!(
		flags.states(),
		vec![
			state(CoreFlag::MaterialsEnabled, "materials_enabled", None, None, false),
			state(CoreFlag::QuickjsEnabled, "quickjs_enabled", None, None, false),
			state(CoreFlag::CollectiblesEnabled, "collectibles_enabled", None, None, false),
		]
	);
}

/// Apps forward every on/off value Remote Config holds, so the list carries
/// keys the core does not declare, and those must not disturb a flag.
#[test]
fn a_firebase_value_decides_a_flag_and_undeclared_keys_are_ignored() {
	let flags = CoreFlags::default();

	flags.set_remote_flags(&[
		RemoteFlag::new(CoreFlag::MaterialsEnabled, true),
		RemoteFlag::new(CoreFlag::QuickjsEnabled, false),
		RemoteFlag { key: "some_app_setting".to_owned(), enabled: true },
	]);

	assert_eq!(
		flags.states(),
		vec![
			state(CoreFlag::MaterialsEnabled, "materials_enabled", Some(true), None, true),
			state(CoreFlag::QuickjsEnabled, "quickjs_enabled", Some(false), None, false),
			state(CoreFlag::CollectiblesEnabled, "collectibles_enabled", None, None, false),
		]
	);
}

/// A key removed from Firebase must stop turning its flag on, so each list
/// replaces the last one instead of adding to it.
#[test]
fn a_flag_missing_from_the_next_list_loses_its_firebase_value() {
	let flags = CoreFlags::default();
	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);

	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::QuickjsEnabled, true)]);

	assert_eq!(
		flags.states(),
		vec![
			state(CoreFlag::MaterialsEnabled, "materials_enabled", None, None, false),
			state(CoreFlag::QuickjsEnabled, "quickjs_enabled", Some(true), None, true),
			state(CoreFlag::CollectiblesEnabled, "collectibles_enabled", None, None, false),
		]
	);
}

/// The debug menu has to win over Firebase in both directions, and keep
/// winning when Firebase changes underneath it.
#[test]
fn an_override_wins_over_the_firebase_value_and_outlives_its_changes() {
	let flags = CoreFlags::default();
	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);

	flags.set_override(CoreFlag::MaterialsEnabled, Some(false));
	flags.set_override(CoreFlag::QuickjsEnabled, Some(true));
	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::QuickjsEnabled, true)]);

	assert_eq!(
		flags.states(),
		vec![
			state(CoreFlag::MaterialsEnabled, "materials_enabled", None, Some(false), false),
			state(CoreFlag::QuickjsEnabled, "quickjs_enabled", Some(true), Some(true), true),
			state(CoreFlag::CollectiblesEnabled, "collectibles_enabled", None, None, false),
		]
	);
}

#[test]
fn clearing_an_override_gives_the_flag_back_to_firebase() {
	let flags = CoreFlags::default();
	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);
	flags.set_override(CoreFlag::MaterialsEnabled, Some(false));

	flags.set_override(CoreFlag::MaterialsEnabled, None);

	assert_eq!(
		flags.states()[0],
		state(CoreFlag::MaterialsEnabled, "materials_enabled", Some(true), None, true)
	);
}

/// The core and the apps act on this read, not on the listed states, so it
/// has to follow every change the states see.
#[test]
fn a_read_follows_the_state() {
	let flags = CoreFlags::default();
	let read = |flags: &CoreFlags| {
		[
			flags.is_enabled(CoreFlag::MaterialsEnabled),
			flags.is_enabled(CoreFlag::QuickjsEnabled),
			flags.is_enabled(CoreFlag::CollectiblesEnabled),
		]
	};
	let mut reads = vec![read(&flags)];

	flags.set_remote_flags(&[
		RemoteFlag::new(CoreFlag::MaterialsEnabled, true),
		RemoteFlag::new(CoreFlag::QuickjsEnabled, true),
	]);
	reads.push(read(&flags));
	flags.set_override(CoreFlag::QuickjsEnabled, Some(false));
	flags.set_override(CoreFlag::CollectiblesEnabled, Some(true));
	reads.push(read(&flags));
	flags.set_remote_flags(&[]);
	reads.push(read(&flags));

	assert_eq!(
		reads,
		vec![[false, false, false], [true, true, false], [true, false, true], [false, false, true],]
	);
}

/// A toggle back to the value the flag has on its own must leave no override
/// behind, or the flag would stop following Firebase for good.
#[test]
fn a_toggle_needs_an_override_only_when_it_differs_from_the_firebase_value() {
	let flags = CoreFlags::default();
	flags.set_remote_flags(&[RemoteFlag::new(CoreFlag::MaterialsEnabled, true)]);

	let needed = [
		flags.override_for(CoreFlag::MaterialsEnabled, true),
		flags.override_for(CoreFlag::MaterialsEnabled, false),
		flags.override_for(CoreFlag::QuickjsEnabled, true),
		flags.override_for(CoreFlag::QuickjsEnabled, false),
	];

	assert_eq!(needed, [None, Some(false), Some(true), None]);
}

/// A stored override is found again by its key, so the key has to read back
/// as the flag it came from, and a key of a flag since removed as nothing.
#[test]
fn a_key_reads_back_as_its_flag() {
	let parsed: Vec<Option<CoreFlag>> =
		["materials_enabled", "collectibles_enabled", "retired_flag"]
			.into_iter()
			.map(|key| key.parse().ok())
			.collect();

	assert_eq!(
		parsed,
		vec![Some(CoreFlag::MaterialsEnabled), Some(CoreFlag::CollectiblesEnabled), None]
	);
}
