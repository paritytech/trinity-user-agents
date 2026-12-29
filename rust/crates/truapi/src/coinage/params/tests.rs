use core::time::Duration;

use scale_info::TypeDef;
use subxt::constants::Address;
use trinity_stack::Document;

use super::*;
use crate::{
	chain::{HashAndNumber, Heads},
	coinage::{
		chain::constants::{max_split_outputs_constant, recycler_ring_exponent_constant},
		testing::{
			PEOPLE_EXTENSION_VERSION, chain_config, chain_params, changed_people_metadata,
			coinage_pallet, decode_metadata, instance_record, people_metadata,
			people_metadata_with_constant,
		},
	},
	test_support::PEOPLE_METADATA_WITH_CLEAR,
};

fn refusal(result: Result<ChainParams, UnsupportedRuntime>) -> String {
	result.expect_err("the check fails").check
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
	assert_eq!(params.asset_unit().get(), instance_record().asset_unit);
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

/// Every amount of the external asset is divided by it.
#[test]
fn an_instance_whose_asset_unit_is_zero_fails_validation() {
	let check = refusal(validate(
		&people_metadata(),
		Some(&InstanceRecord { asset_unit: 0 }),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	));
	assert_eq!(check, "the asset unit of the instance is zero");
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

/// The People runtime without the call `name` of the coinage pallet.
fn people_metadata_without_call(name: &str) -> Metadata {
	changed_people_metadata(|runtime| {
		let calls = coinage_pallet(runtime).calls.as_ref().expect("the pallet has calls").ty.id;
		let mut types = runtime.types.types.iter_mut();
		let calls = types.find(|registered| registered.id == calls).expect("the calls have a type");
		let TypeDef::Variant(definition) = &mut calls.ty.type_def else {
			panic!("the calls are an enum");
		};
		definition.variants.retain(|call| call.name != name);
	})
}

/// Without the check, every payment on such a runtime would fail when it is built,
/// after the user agreed to it.
#[test]
fn a_runtime_without_a_call_fails_validation_and_names_the_call() {
	let check = refusal(validate(
		&people_metadata_without_call(chain::UNLOAD_INTO_EXTERNAL),
		Some(&instance_record()),
		Some(16),
		PEOPLE_EXTENSION_VERSION,
		chain_config(),
	));
	assert_eq!(check, "no call Coinage::unload_recycler_into_external_asset");
}

/// Splitting the largest coin down to one cent creates one coin more than the
/// largest exponent, here 15. With a lower limit some amounts could not be paid.
#[test]
fn a_split_limit_below_the_number_of_exponents_fails_validation() {
	let validate_with = |limit: u32| {
		let metadata = people_metadata_with_constant(max_split_outputs_constant(), limit);
		let record = instance_record();
		validate(&metadata, Some(&record), Some(16), PEOPLE_EXTENSION_VERSION, chain_config())
	};

	let check = refusal(validate_with(14));

	assert_eq!(check, "the per-split output cap is 14, not above the largest exponent 14");
	assert!(validate_with(15).is_ok(), "15 outputs are enough for exponent 14");
}

/// The People runtime whose recycler rings have the size class `size`.
fn people_metadata_with_ring_size(size: &str) -> Metadata {
	changed_people_metadata(|runtime| {
		let name = recycler_ring_exponent_constant().constant_name().to_owned();
		let mut constants = coinage_pallet(runtime).constants.iter();
		let constant = constants.find(|constant| constant.name == name).expect("the constant");
		let (class, current) = (constant.ty.id, constant.value[0]);
		let mut types = runtime.types.types.iter_mut();
		let class = types.find(|registered| registered.id == class).expect("it has a type");
		let TypeDef::Variant(classes) = &mut class.ty.type_def else {
			panic!("the size class is an enum");
		};
		let mut variants = classes.variants.iter_mut();
		let variant = variants.find(|variant| variant.index == current).expect("its own class");
		variant.name = size.to_owned();
	})
}

/// The core can make ring proofs only in rings of 2^9, 2^10 and 2^14 keys. In a ring
/// of another size no entry could be unloaded, so the money loaded into it would be
/// stuck.
#[test]
fn a_recycler_ring_of_a_size_without_proofs_fails_validation() {
	let validate_with = |size: &str| {
		let metadata = people_metadata_with_ring_size(size);
		let record = instance_record();
		validate(&metadata, Some(&record), Some(16), PEOPLE_EXTENSION_VERSION, chain_config())
	};

	for size in ["R2e9", "R2e10", "R2e14"] {
		assert!(validate_with(size).is_ok(), "{size} has proofs");
	}
	let check = refusal(validate_with("R2e12"));
	assert!(check.starts_with("constant RecyclerRingExponent: "), "{check}");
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

/// The window starts at the finalized block, but the transaction is sent at the best
/// one. Without the blocks between them, a transaction would be too old on a chain
/// whose finality is slow.
#[test]
fn a_validity_window_covers_two_minutes_after_the_best_block() {
	let block = |number| HashAndNumber { hash: H256::zero(), number };
	let window_with_finality_lag = |lag: u64| {
		let heads = Heads { finalized: block(1_000), best: block(1_000 + lag) };
		chain_params().validity_window(&heads)
	};

	assert_eq!(window_with_finality_lag(0), 128);
	assert_eq!(window_with_finality_lag(63), 128);
	assert_eq!(window_with_finality_lag(64), 256);
	assert_eq!(window_with_finality_lag(5_000), 256, "a claim may not be valid any longer");
}

#[test]
fn the_rescue_margin_must_exceed_the_longest_wait() {
	let metadata = people_metadata();
	let token_period = Duration::from_secs(86_400);
	let window = Duration::from_secs(2 * 256);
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
