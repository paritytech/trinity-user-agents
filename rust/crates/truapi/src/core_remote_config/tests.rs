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
	states.retain(|state| keys.contains(&state.key));
	states.sort_by_key(|state| keys.iter().position(|key| *key == state.key));
	states
}

fn state(
	key: CoreRemoteConfig,
	name: &str,
	remote: Option<CoreRemoteConfigValue>,
	overridden: Option<CoreRemoteConfigValue>,
	value: CoreRemoteConfigValue,
) -> CoreRemoteConfigState {
	CoreRemoteConfigState { key, name: name.to_owned(), remote, overridden, sensitive: false, value }
}

/// The row a successful edit would leave in storage.
fn stored_override(
	table: &CoreRemoteConfigTable,
	key: CoreRemoteConfig,
	value: CoreRemoteConfigValue,
) -> Result<Option<String>, WrongValueType> {
	let mut stored = None;
	table.set_override(key, value, |row| {
		stored = row;
		Ok::<_, WrongValueType>(())
	})?;
	Ok(stored)
}

fn edit(table: &CoreRemoteConfigTable, key: CoreRemoteConfig, value: CoreRemoteConfigValue) {
	stored_override(table, key, value).expect("the value is of the key's type");
}

/// The names are the contract with Remote Config, and the fallbacks are what
/// each reader gets on a device Firebase has not reached yet: a renamed
/// variant is a different key, and a fallback of another type breaks every
/// reader of that key.
#[test]
fn every_key_reads_its_fallback_under_its_remote_config_name() {
	let table = CoreRemoteConfigTable::default();

	let declared: Vec<(String, CoreRemoteConfigValue)> =
		table.states().into_iter().map(|state| (state.name, state.value)).collect();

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
	assert_eq!(declared, expected.map(|(name, value)| (name.to_owned(), value)));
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
			key: IssueProxyApiKey,
			name: "issue_proxy_api_key".to_owned(),
			remote: None,
			overridden: None,
			sensitive: true,
			value: text(""),
		}]
	);
}

/// Firebase holds every value as a string, so each key has to read its own
/// type out of it, whitespace around an on/off value or a number included,
/// and a key the core does not declare must not disturb one it does.
#[test]
fn a_firebase_string_is_read_as_the_type_its_key_declares() {
	let table = CoreRemoteConfigTable::default();

	table.set_remote_values(&[
		CoreRemoteConfigRawValue::new(MaterialsEnabled, " true\n"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, " 1042\n"),
		CoreRemoteConfigRawValue::new(AppUpdateUrlIos, " https://example.org/update "),
		CoreRemoteConfigRawValue::new(IssueProxyUrl, ""),
		CoreRemoteConfigRawValue { name: "some_app_setting".to_owned(), raw: "true".to_owned() },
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
		CoreRemoteConfigRawValue::new(MaterialsEnabled, "1"),
		CoreRemoteConfigRawValue::new(CollectiblesEnabled, "TRUE"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "12.5"),
		CoreRemoteConfigRawValue::new(AppUpdateLatestBuildIos, ""),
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
	table.set_remote_values(&[CoreRemoteConfigRawValue::new(MaterialsEnabled, "true")]);

	table.set_remote_values(&[CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);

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
		CoreRemoteConfigRawValue::new(MaterialsEnabled, "true"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7"),
	]);

	edit(&table, MaterialsEnabled, Bool(false));
	edit(&table, AppUpdateMinimumBuildIos, Number(9000));
	edit(&table, AppUpdateUrlIos, text("https://example.org/mine"));
	table.set_remote_values(&[CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "8")]);

	assert_eq!(
		states_of(&table, &[MaterialsEnabled, AppUpdateMinimumBuildIos, AppUpdateUrlIos]),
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
	);
}

/// An edit back to the value the key has on its own must leave no override
/// behind, or the key would stop following Firebase for good. With no
/// Firebase value that is the fallback, so a tester can still clear an
/// override by typing it.
#[test]
fn an_edit_back_to_the_value_without_an_override_clears_it() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	edit(&table, AppUpdateMinimumBuildIos, Number(9000));
	edit(&table, AppUpdateLatestBuildIos, Number(9000));
	edit(&table, AppUpdateUrlIos, text("https://example.org/mine"));

	edit(&table, AppUpdateMinimumBuildIos, Number(7));
	edit(&table, AppUpdateLatestBuildIos, Number(0));
	edit(&table, AppUpdateUrlIos, text(""));

	assert_eq!(
		states_of(&table, &[AppUpdateMinimumBuildIos, AppUpdateLatestBuildIos, AppUpdateUrlIos]),
		vec![
			state(
				AppUpdateMinimumBuildIos,
				"app_update_minimum_build_ios",
				Some(Number(7)),
				None,
				Number(7)
			),
			state(AppUpdateLatestBuildIos, "app_update_latest_build_ios", None, None, Number(0)),
			state(AppUpdateUrlIos, "app_update_url_ios", None, None, text("")),
		]
	);
}

/// Whoever stores overrides writes what the edit names and removes the row
/// when it names nothing, so the stored row has to follow the same rule as
/// the read: a row only for a value the key does not read on its own.
#[test]
fn an_edit_stores_an_override_only_when_it_differs_from_the_value_without_one() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7")]);
	edit(&table, AppUpdateMinimumBuildIos, Number(9000));
	let stored = |key, value| stored_override(&table, key, value);

	let stored = [
		stored(AppUpdateMinimumBuildIos, Number(7)),
		stored(AppUpdateMinimumBuildIos, Number(0)),
		stored(AppUpdateUrlIos, text("")),
		stored(AppUpdateUrlIos, text(" https://example.org/mine ")),
		stored(MaterialsEnabled, Bool(true)),
	];

	assert_eq!(
		stored,
		[
			Ok(None),
			Ok(Some("0".to_owned())),
			Ok(None),
			Ok(Some(" https://example.org/mine ".to_owned())),
			Ok(Some("true".to_owned())),
		]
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
		CoreRemoteConfigRawValue::new(MaterialsEnabled, "true"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "7"),
	]);
	reads.push(read(&table));
	edit(&table, AppUpdateMinimumBuildIos, Number(9000));
	edit(&table, AppUpdateUrlIos, text("https://example.org/mine"));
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

/// A read always answers the type its key declares. An override of another
/// type would send every reader of that key down its fallback branch with
/// nothing in the debug menu to show why.
#[test]
fn an_edit_to_a_value_of_another_type_is_refused() {
	let table = CoreRemoteConfigTable::default();

	let refused = [
		stored_override(&table, AppUpdateMinimumBuildIos, text("9001")),
		stored_override(&table, MaterialsEnabled, Number(1)),
		stored_override(&table, AppUpdateUrlIos, Bool(true)),
		stored_override(&table, MaterialsEnabled, text("true")),
	];

	assert_eq!(
		refused,
		[Err(WrongValueType), Err(WrongValueType), Err(WrongValueType), Err(WrongValueType)]
	);
}

/// Stored overrides come back as strings under key names. One whose key the
/// core no longer declares, or whose key has since changed its type, must
/// not stop the app that still holds it from launching.
#[test]
fn restored_overrides_are_read_by_name_and_type_and_the_rest_passed_over() {
	let table = CoreRemoteConfigTable::default();
	edit(&table, MaterialsEnabled, Bool(true));

	table.restore_overrides(&[
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "9000"),
		CoreRemoteConfigRawValue::new(AppUpdateLatestBuildIos, "not a number"),
		CoreRemoteConfigRawValue::new(AppUpdateUrlIos, "https://example.org/mine"),
		CoreRemoteConfigRawValue { name: "retired_key".to_owned(), raw: "true".to_owned() },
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

	let read_back = values.clone().map(|(key, value)| key.parse(&value.to_raw()));

	assert_eq!(read_back, values.map(|(_, value)| Some(value)));
}
