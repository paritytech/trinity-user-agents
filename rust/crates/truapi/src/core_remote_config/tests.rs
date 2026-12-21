use super::*;
use CoreRemoteConfig::*;
use CoreRemoteConfigValue::{Bool, Number, Text};

fn text(text: &str) -> CoreRemoteConfigValue {
	Text(text.to_owned())
}

/// The states of `keys` in `table`, in the order `keys` names them.
fn states_of(
	table: &CoreRemoteConfigTable,
	keys: &[CoreRemoteConfig],
) -> Vec<CoreRemoteConfigState> {
	let mut states = table.states();
	states.retain(|state| keys.contains(&state.config));
	states.sort_by_key(|state| keys.iter().position(|key| *key == state.config));
	states
}

fn state(
	config: CoreRemoteConfig,
	key: &str,
	remote: Option<CoreRemoteConfigValue>,
	overridden: Option<CoreRemoteConfigValue>,
	value: CoreRemoteConfigValue,
) -> CoreRemoteConfigState {
	CoreRemoteConfigState { config, key: key.to_owned(), remote, overridden, sensitive: false, value }
}

/// The names are the contract with Remote Config, and the fallbacks are what
/// each reader gets on a device Firebase has not reached yet: a renamed
/// variant is a different key, and a fallback of another type breaks every
/// reader of that key.
#[test]
fn every_key_reads_its_fallback_under_its_remote_config_name() {
	let table = CoreRemoteConfigTable::default();

	let declared: Vec<(String, CoreRemoteConfigValue)> =
		table.states().into_iter().map(|state| (state.key, state.value)).collect();

	let expected = [
		("materials_enabled", Bool(false)),
		("collectibles_enabled", Bool(false)),
		("app_update_minimum_build_ios", Number(0)),
		("app_update_latest_build_ios", Number(0)),
		("app_update_url_ios", text("")),
		("app_update_minimum_build_android", Number(0)),
		("app_update_latest_build_android", Number(0)),
		("app_update_url_android", text("")),
		("issue_proxy_url", text("")),
		("issue_proxy_api_key", text("")),
		("funding_config", text("")),
		("payment_asset_config", text("")),
		("coinage_privacy_config", text("")),
		("chains_v2", text("")),
		("chains", text("")),
		("w3s_merchants", text("")),
		("app_sharing_url", text("")),
		("latest_ios_version", text("")),
		("cross_chain_transfers", text("")),
		("xcm_general_config", text("")),
		("identity_backend_url", text("")),
		("ipfs_gateway_url", text("")),
		("coinage_instance_id", text("")),
		("dot_ns_config", text("")),
		("account_data_store_config", text("")),
		("transaction_extension_versions", text("")),
	];
	assert_eq!(declared, expected.map(|(key, value)| (key.to_owned(), value)));
}

/// A screenshot of a debug menu must not show the issue proxy's key, and
/// hiding any other value would only make the menu harder to use.
#[test]
fn only_the_issue_proxy_api_key_is_sensitive() {
	let table = CoreRemoteConfigTable::default();

	let mut states = table.states();
	states.retain(|state| state.sensitive);

	assert_eq!(
		states,
		vec![CoreRemoteConfigState {
			config: IssueProxyApiKey,
			key: "issue_proxy_api_key".to_owned(),
			remote: None,
			overridden: None,
			sensitive: true,
			value: text(""),
		}]
	);
}

/// Firebase holds every value as a string, so each key has to read its own
/// type out of it, and a key the core does not declare must not disturb one
/// it does.
#[test]
fn a_firebase_string_is_read_as_the_type_its_key_declares() {
	let table = CoreRemoteConfigTable::default();

	table.set_remote_values(&[
		RemoteValue::new(MaterialsEnabled, "true"),
		RemoteValue::new(AppUpdateMinimumBuildIos, " 1042\n"),
		RemoteValue::new(AppUpdateUrlIos, " https://example.org/update "),
		RemoteValue::new(IssueProxyUrl, ""),
		RemoteValue { key: "some_app_setting".to_owned(), raw: "true".to_owned() },
	]);

	assert_eq!(
		states_of(&table, &[MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos, IssueProxyUrl]),
		vec![
			state(MaterialsEnabled, "materials_enabled", Some(Bool(true)), None, Bool(true)),
			state(
				AppUpdateMinimumBuildIos,
				"app_update_minimum_build_ios",
				Some(Number(1042)),
				None,
				Number(1042)
			),
			state(
				AppUpdateUrlIos,
				"app_update_url_ios",
				Some(text(" https://example.org/update ")),
				None,
				text(" https://example.org/update ")
			),
			state(IssueProxyUrl, "issue_proxy_url", Some(text("")), None, text("")),
		]
	);
}

/// A reader matches on the type its key declares, so a string of another
/// type must never reach it: the key reads its fallback instead.
#[test]
fn a_string_that_is_not_of_its_keys_type_is_dropped() {
	let table = CoreRemoteConfigTable::default();

	table.set_remote_values(&[
		RemoteValue::new(MaterialsEnabled, "1"),
		RemoteValue::new(CollectiblesEnabled, "TRUE"),
		RemoteValue::new(AppUpdateMinimumBuildIos, "12.5"),
		RemoteValue::new(AppUpdateLatestBuildIos, ""),
	]);

	assert_eq!(
		states_of(
			&table,
			&[MaterialsEnabled, CollectiblesEnabled, AppUpdateMinimumBuildIos, AppUpdateLatestBuildIos]
		),
		vec![
			state(MaterialsEnabled, "materials_enabled", None, None, Bool(false)),
			state(CollectiblesEnabled, "collectibles_enabled", None, None, Bool(false)),
			state(AppUpdateMinimumBuildIos, "app_update_minimum_build_ios", None, None, Number(0)),
			state(AppUpdateLatestBuildIos, "app_update_latest_build_ios", None, None, Number(0)),
		]
	);
}

/// A key removed from Firebase must stop deciding its value, so each list
/// replaces the last one instead of adding to it.
#[test]
fn a_key_missing_from_the_next_list_loses_its_firebase_value() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[RemoteValue::new(MaterialsEnabled, "true")]);

	table.set_remote_values(&[RemoteValue::new(AppUpdateMinimumBuildIos, "7")]);

	assert_eq!(
		states_of(&table, &[MaterialsEnabled, AppUpdateMinimumBuildIos]),
		vec![
			state(MaterialsEnabled, "materials_enabled", None, None, Bool(false)),
			state(
				AppUpdateMinimumBuildIos,
				"app_update_minimum_build_ios",
				Some(Number(7)),
				None,
				Number(7)
			),
		]
	);
}

/// The debug menu has to win over Firebase for every type, and keep winning
/// when Firebase changes underneath it.
#[test]
fn an_override_wins_over_the_firebase_value_and_outlives_its_changes() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[
		RemoteValue::new(MaterialsEnabled, "true"),
		RemoteValue::new(AppUpdateMinimumBuildIos, "7"),
	]);

	let accepted = [
		table.set_override(MaterialsEnabled, Some(Bool(false))),
		table.set_override(AppUpdateMinimumBuildIos, Some(Number(9000))),
		table.set_override(AppUpdateUrlIos, Some(text("https://example.org/mine"))),
	];
	table.set_remote_values(&[RemoteValue::new(AppUpdateMinimumBuildIos, "8")]);

	assert_eq!(
		(accepted, states_of(&table, &[MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos])),
		(
			[Ok(()), Ok(()), Ok(())],
			vec![
				state(MaterialsEnabled, "materials_enabled", None, Some(Bool(false)), Bool(false)),
				state(
					AppUpdateMinimumBuildIos,
					"app_update_minimum_build_ios",
					Some(Number(8)),
					Some(Number(9000)),
					Number(9000)
				),
				state(
					AppUpdateUrlIos,
					"app_update_url_ios",
					None,
					Some(text("https://example.org/mine")),
					text("https://example.org/mine")
				),
			]
		)
	);
}

#[test]
fn clearing_an_override_gives_the_key_back_to_firebase() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[RemoteValue::new(AppUpdateMinimumBuildIos, "7")]);
	table.set_override(AppUpdateMinimumBuildIos, Some(Number(9000))).unwrap();

	table.set_override(AppUpdateMinimumBuildIos, None).unwrap();

	assert_eq!(
		states_of(&table, &[AppUpdateMinimumBuildIos]),
		vec![state(
			AppUpdateMinimumBuildIos,
			"app_update_minimum_build_ios",
			Some(Number(7)),
			None,
			Number(7)
		)]
	);
}

/// The core and the apps act on this read, not on the listed states, so it
/// has to follow every change the states see.
#[test]
fn a_read_follows_the_state() {
	let table = CoreRemoteConfigTable::default();
	let read = |table: &CoreRemoteConfigTable| {
		[
			table.value(MaterialsEnabled),
			table.value(AppUpdateMinimumBuildIos),
			table.value(AppUpdateUrlIos),
		]
	};
	let mut reads = vec![read(&table)];

	table.set_remote_values(&[
		RemoteValue::new(MaterialsEnabled, "true"),
		RemoteValue::new(AppUpdateMinimumBuildIos, "7"),
	]);
	reads.push(read(&table));
	table.set_override(AppUpdateMinimumBuildIos, Some(Number(9000))).unwrap();
	table.set_override(AppUpdateUrlIos, Some(text("https://example.org/mine"))).unwrap();
	reads.push(read(&table));
	table.set_remote_values(&[]);
	reads.push(read(&table));

	assert_eq!(
		reads,
		vec![
			[Bool(false), Number(0), text("")],
			[Bool(true), Number(7), text("")],
			[Bool(true), Number(9000), text("https://example.org/mine")],
			[Bool(false), Number(9000), text("https://example.org/mine")],
		]
	);
}

/// An edit back to the value the key has on its own must leave no override
/// behind, or the key would stop following Firebase for good. With no
/// Firebase value that is the fallback, so a tester can still clear an
/// override by typing it.
#[test]
fn an_edit_needs_an_override_only_when_it_differs_from_the_value_without_one() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[RemoteValue::new(AppUpdateMinimumBuildIos, "7")]);
	table.set_override(AppUpdateMinimumBuildIos, Some(Number(9000))).unwrap();

	let needed = [
		table.override_for(AppUpdateMinimumBuildIos, Number(7)),
		table.override_for(AppUpdateMinimumBuildIos, Number(0)),
		table.override_for(AppUpdateUrlIos, text("")),
		table.override_for(AppUpdateUrlIos, text("https://example.org/mine")),
		table.override_for(MaterialsEnabled, Bool(true)),
	];

	assert_eq!(
		needed,
		[
			Ok(None),
			Ok(Some(Number(0))),
			Ok(None),
			Ok(Some(text("https://example.org/mine"))),
			Ok(Some(Bool(true))),
		]
	);
}

/// A read always answers the type its key declares. An override of another
/// type would send every reader of that key down its fallback branch with
/// nothing in the debug menu to show why.
#[test]
fn an_override_of_another_type_is_refused_and_changes_nothing() {
	let table = CoreRemoteConfigTable::default();
	table.set_override(AppUpdateMinimumBuildIos, Some(Number(9000))).unwrap();

	let refused = (
		table.set_override(AppUpdateMinimumBuildIos, Some(text("9001"))),
		table.set_override(MaterialsEnabled, Some(Number(1))),
		table.override_for(AppUpdateUrlIos, Bool(true)),
		table.override_for(MaterialsEnabled, text("true")),
	);

	assert_eq!(
		(refused, states_of(&table, &[MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos])),
		(
			(Err(WrongValueType), Err(WrongValueType), Err(WrongValueType), Err(WrongValueType)),
			vec![
				state(MaterialsEnabled, "materials_enabled", None, None, Bool(false)),
				state(
					AppUpdateMinimumBuildIos,
					"app_update_minimum_build_ios",
					None,
					Some(Number(9000)),
					Number(9000)
				),
				state(AppUpdateUrlIos, "app_update_url_ios", None, None, text("")),
			]
		)
	);
}

/// Stored overrides come back as strings under key names. One whose key the
/// core no longer declares, or whose key has since changed its type, must
/// not stop the app that still holds it from launching.
#[test]
fn restored_overrides_are_read_by_key_and_type_and_the_rest_passed_over() {
	let table = CoreRemoteConfigTable::default();
	table.set_override(MaterialsEnabled, Some(Bool(true))).unwrap();

	table.restore_overrides(&[
		RemoteValue::new(AppUpdateMinimumBuildIos, "9000"),
		RemoteValue::new(AppUpdateLatestBuildIos, "not a number"),
		RemoteValue::new(AppUpdateUrlIos, "https://example.org/mine"),
		RemoteValue { key: "retired_key".to_owned(), raw: "true".to_owned() },
	]);

	assert_eq!(
		states_of(
			&table,
			&[MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateLatestBuildIos, AppUpdateUrlIos]
		),
		vec![
			state(MaterialsEnabled, "materials_enabled", None, None, Bool(false)),
			state(
				AppUpdateMinimumBuildIos,
				"app_update_minimum_build_ios",
				None,
				Some(Number(9000)),
				Number(9000)
			),
			state(AppUpdateLatestBuildIos, "app_update_latest_build_ios", None, None, Number(0)),
			state(
				AppUpdateUrlIos,
				"app_update_url_ios",
				None,
				Some(text("https://example.org/mine")),
				text("https://example.org/mine")
			),
		]
	);
}

/// An override is stored as the string its value writes and restored by
/// parsing that string, so the two have to agree for every type, down to
/// the whitespace of a text value.
#[test]
fn a_value_reads_back_from_the_string_it_writes() {
	let values = [
		(MaterialsEnabled, Bool(true)),
		(MaterialsEnabled, Bool(false)),
		(AppUpdateMinimumBuildIos, Number(-3)),
		(AppUpdateMinimumBuildIos, Number(i64::MAX)),
		(AppUpdateUrlIos, text("")),
		(AppUpdateUrlIos, text(" {\"a\": 1}\n")),
	];

	let read_back = values.clone().map(|(config, value)| config.parse(&value.to_raw()));

	assert_eq!(read_back, values.map(|(_, value)| Some(value)));
}

/// A stored override is found again by its key, so the key has to read back
/// as the variant it came from, and a key since removed as nothing.
#[test]
fn a_key_name_reads_back_as_its_key() {
	let parsed: Vec<Option<CoreRemoteConfig>> = ["materials_enabled", "chains_v2", "retired_key"]
		.into_iter()
		.map(|key| key.parse().ok())
		.collect();

	assert_eq!(parsed, vec![Some(MaterialsEnabled), Some(ChainsV2), None]);
}
