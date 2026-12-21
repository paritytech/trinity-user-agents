use super::*;
use CoreRemoteConfig::*;
use CoreRemoteConfigValue::{Bool, Number, Text};

fn text(text: &str) -> CoreRemoteConfigValue {
	Text(text.to_owned())
}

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

#[test]
fn only_the_issue_proxy_api_key_is_sensitive() {
	let states = CoreRemoteConfigTable::default().states();
	let sensitive: Vec<_> =
		states.iter().filter(|state| state.sensitive).map(|state| state.key).collect();
	assert_eq!(sensitive, [IssueProxyApiKey]);
}

#[test]
fn each_snapshot_replaces_missing_and_malformed_values_with_fallbacks() {
	let table = CoreRemoteConfigTable::default();
	table.set_remote_values(&[
		CoreRemoteConfigRawValue::new(MaterialsEnabled, " true\n"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, " 1042\n"),
		CoreRemoteConfigRawValue::new(AppUpdateUrlIos, " https://example.org/update "),
		CoreRemoteConfigRawValue::new(IssueProxyUrl, ""),
	]);

	let remote: Vec<_> = table
		.states()
		.into_iter()
		.filter_map(|state| Some((state.key, state.remote?)))
		.collect();
	assert_eq!(
		remote,
		[
			(MaterialsEnabled, Bool(true)),
			(AppUpdateMinimumBuildIos, Number(1042)),
			(AppUpdateUrlIos, text(" https://example.org/update ")),
			(IssueProxyUrl, text("")),
		]
	);

	table.set_remote_values(&[
		CoreRemoteConfigRawValue::new(MaterialsEnabled, "1"),
		CoreRemoteConfigRawValue::new(CollectiblesEnabled, "TRUE"),
		CoreRemoteConfigRawValue::new(AppUpdateMinimumBuildIos, "12.5"),
		CoreRemoteConfigRawValue::new(AppUpdateLatestBuildIos, ""),
	]);
	assert_eq!(table.states(), CoreRemoteConfigTable::default().states());
}
