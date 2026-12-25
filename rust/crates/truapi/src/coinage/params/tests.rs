use core::time::Duration;

use parity_scale_codec::Decode;
use trinity_stack::Document;

use super::*;
use crate::{
	coinage::testing::{
		PEOPLE_EXTENSION_VERSION, chain_config, chain_params, instance_record, people_metadata,
	},
	test_support::PEOPLE_METADATA_WITH_CLEAR,
};

fn refusal(result: Result<ChainParams, UnsupportedRuntime>) -> String {
	result.expect_err("the check fails").check
}

fn decode_metadata(bytes: &[u8]) -> Metadata {
	let prefixed = frame_metadata::RuntimeMetadataPrefixed::decode(&mut &bytes[..]).unwrap();
	Metadata::try_from(prefixed).unwrap()
}

#[test]
fn the_people_runtime_gives_the_published_limits() {
	let params = chain_params();
	assert_eq!(params.largest_exponent().get(), 14);
	assert_eq!(params.exponents().count(), 15);
	assert_eq!(params.max_split_outputs(), 32);
	assert_eq!(params.max_unload_entries(), 64);
	assert_eq!(params.max_load_entries(), 10);
	assert_eq!(params.ring_size(), 767);
	assert_eq!(params.token_period(), Duration::from_secs(86_400));
	assert_eq!(params.lock_period(), Duration::from_secs(60));
	assert_eq!(params.instance(), &instance_record());
}

#[test]
fn the_age_cutoff_is_two_below_the_maximum_or_the_fallback() {
	let metadata = people_metadata();
	let with_maximum = validate(
		&metadata,
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	);
	assert_eq!(with_maximum.map(|params| params.age_cutoff()), Ok(14));
	let lower = validate(
		&metadata,
		Some(&instance_record()),
		Some(10),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	);
	assert_eq!(lower.map(|params| params.age_cutoff()), Ok(8));
	let config = ChainConfig { fallback_age_cutoff: 12, ..chain_config() };
	let without =
		validate(&metadata, Some(&instance_record()), None, PEOPLE_EXTENSION_VERSION, config);
	assert_eq!(without.map(|params| params.age_cutoff()), Ok(12));
}

#[test]
fn a_missing_instance_fails_validation() {
	let check = refusal(validate(
		&people_metadata(),
		None,
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	));
	assert_eq!(check, "no instance 0");
}

#[test]
fn a_runtime_without_the_pallet_fails_validation() {
	let asset_hub = decode_metadata(include_bytes!(
		"../../../tests/fixtures/paseo-next-asset-hub-3004000-metadata.scale"
	));
	let check = refusal(validate(
		&asset_hub,
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	));
	assert_eq!(check, "no pallet Coinage");
}

/// The People runtime carries the coinage origins in extension pipeline 1, not
/// 0. With a mapping to another pipeline, or without one, the core would build
/// transactions the chain refuses, so the check has to say what is wrong.
#[test]
fn a_pipeline_without_the_coinage_extension_fails_validation() {
	let metadata = decode_metadata(PEOPLE_METADATA_WITH_CLEAR);
	let validate_with = |extension_version| {
		validate(&metadata, Some(&instance_record()), Some(16), extension_version, chain_config())
	};

	assert_eq!(refusal(validate_with(Some(0))), "pipeline 0 has no AsCoinage");
	assert_eq!(refusal(validate_with(Some(7))), "no extension pipeline 7");
	assert_eq!(
		refusal(validate_with(None)),
		"the host maps the People chain to no extension pipeline"
	);
	assert!(validate_with(Some(1)).is_ok(), "pipeline 1 carries the coinage origins");
}

/// The People genesis of a stack the repository bundles.
fn bundled_people_genesis(stack: &[u8]) -> H256 {
	let document = Document::parse(stack).expect("the bundled stack parses");
	H256(
		document
			.descriptor()
			.chain("People")
			.expect("the stack has a People chain")
			.genesis(),
	)
}

/// The runtime does not publish the lifetime. With the shorter one a wallet on
/// Polkadot would give up entries that still have 275 days, and with the longer
/// one a test network's entries would never be rescued.
#[test]
fn each_network_has_its_own_ring_lifetime() {
	let polkadot = bundled_people_genesis(include_bytes!("../../../../../../stacks/polkadot.json"));
	let paseo =
		bundled_people_genesis(include_bytes!("../../../../../../stacks/paseo-next-v2.json"));
	let imported_by_link = H256([7; 32]);
	let lifetime_in_days =
		|genesis| ChainConfig::shipped(0, genesis).ring_lifetime.as_secs() / SECONDS_PER_DAY;

	assert_eq!(lifetime_in_days(polkadot), 365);
	assert_eq!(lifetime_in_days(paseo), 90);
	assert_eq!(lifetime_in_days(imported_by_link), 90);
}

#[test]
fn the_longest_window_must_be_an_era_period_within_the_claim_window() {
	let metadata = people_metadata();
	let record = instance_record();
	for window in [0, 2, 63, 8_192] {
		let config = ChainConfig { longest_window: window, ..chain_config() };
		let check =
			refusal(validate(&metadata, Some(&record), Some(16), PEOPLE_EXTENSION_VERSION, config));
		let expected = format!(
			"the longest validity window is {window} blocks, not a power of two from 4 to 4096"
		);
		assert_eq!(check, expected);
	}
	let longest = ChainConfig { longest_window: 4_096, max_claim_window: 4_096, ..chain_config() };
	let accepted = validate(&metadata, Some(&record), Some(16), PEOPLE_EXTENSION_VERSION, longest);
	assert!(accepted.is_ok(), "an era encodes 4,096 blocks exactly: {accepted:?}");
	let config = ChainConfig { longest_window: 512, max_claim_window: 256, ..chain_config() };
	let check =
		refusal(validate(&metadata, Some(&record), Some(16), PEOPLE_EXTENSION_VERSION, config));
	assert_eq!(
		check,
		"the longest validity window is 512 blocks, above the maximum claim window of 256"
	);
}

#[test]
fn the_rescue_margin_must_exceed_the_longest_wait() {
	let metadata = people_metadata();
	let token_period = Duration::from_secs(86_400);
	let window = Duration::from_secs(2 * 64);
	let exactly = token_period + window + MAX_REBUILD_COOLDOWN;
	let config = ChainConfig { rescue_margin: exactly, ..chain_config() };
	let check = refusal(validate(
		&metadata,
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		config,
	));
	assert!(check.starts_with(&format!("the rescue margin is {exactly:?}, not above")), "{check}");
	let config = ChainConfig { rescue_margin: exactly + Duration::from_secs(1), ..chain_config() };
	let accepted =
		validate(&metadata, Some(&instance_record()), Some(16), PEOPLE_EXTENSION_VERSION, config);
	assert!(accepted.is_ok(), "one second more than the longest wait is enough: {accepted:?}");
}

#[test]
fn a_reserve_share_above_100_fails_validation() {
	let config = ChainConfig { reserve_share: 101, ..chain_config() };
	let check = refusal(validate(
		&people_metadata(),
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		config,
	));
	assert_eq!(check, "the token reserve share is 101 percent, above 100");
}
