use futures::executor::block_on;

use super::*;
use crate::{
	native::NativeRuntimeConfigError,
	stack::{fixtures, payment_asset_reads::PaymentAssetFacts},
	store::open_memory_core_db,
};

/// The nightly stack, paying in pUSD, whose chains run as `cache_key` names
/// them.
fn nightly(cache_key: &str) -> StackServices {
	let chains = vec![
		fixtures::chain("AssetHub", "nightly-ah", [0xcc; 32], cache_key),
		fixtures::chain("People", "nightly-people", [0xa1; 32], cache_key),
	];
	StackServices {
		payment_asset: Some(fixtures::nightly_pusd()),
		..fixtures::services(chains, Vec::new())
	}
}

/// The host pays in the copy on People, which it finds under the asset's
/// location there, and the core never saw either value before it read Asset
/// Hub. A host that got facts of chains that have since restarted would pay in
/// an asset that is gone, so those count as none.
#[test]
fn the_payment_asset_is_described_where_it_is_paid_in_once_its_running_chain_was_read() {
	let db = open_memory_core_db();
	let services = nightly("first");
	let facts = |services: &StackServices| {
		block_on(services.stored_chain_facts(&db)).expect("the database reads")
	};
	let before_any_read = facts(&services);
	let token = Token::try_new("pUSD".to_owned(), 6).expect("pUSD is within a token's limits");
	let read = PaymentAssetFacts { pallet_index: 50, token: token.clone() };
	let issued = IssuedPaymentAsset::of(&services).expect("the services name a payment asset");
	block_on(issued.store_facts(&db, Some(read))).expect("the facts are kept");

	let pusd = ChainFacts {
		payment_asset: Some(HeldAsset {
			asset_id: 1,
			token,
			pallet: "Assets".to_owned(),
			key: "0x010300711704320576c8eb0b".to_owned(),
		}),
	};
	assert_eq!(
		[before_any_read, facts(&services), facts(&nightly("restarted"))],
		[HashMap::new(), HashMap::from([("nightly-people".to_owned(), pusd)]), HashMap::new(),]
	);
}

/// The app keeps the chains it has when it cannot take the facts. Told that
/// there are none, it would save its chains without the payment asset, and
/// nothing would tell it to take the facts again.
#[test]
fn a_database_that_does_not_open_is_a_failure_and_not_an_absence_of_facts() {
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");

	let facts = nightly("first").chain_facts(not_a_directory.path().to_string_lossy().into_owned());

	assert!(matches!(facts, Err(NativeRuntimeConfigError::DatabaseUnavailable { .. })));
}
