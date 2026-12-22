use super::*;
use crate::stack::{fixtures, payment_asset_reads::PaymentAssetFacts};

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
/// location there, and the core never saw either value before it read the
/// chains. A host that got facts of chains that have since restarted would
/// pay in an asset that is gone, so those count as none. A database that does
/// not open leaves the host with what its own config says.
#[test]
fn the_payment_asset_is_described_on_both_chains_once_the_running_chains_were_read() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let not_a_directory = tempfile::NamedTempFile::new().expect("a temporary file");
	let services = nightly("first");
	let facts = |services: &StackServices, directory: &Path| {
		services.chain_facts(directory.to_string_lossy().into_owned())
	};
	let before_any_read = facts(&services, directory.path());
	let token = Token::try_new("pUSD".to_owned(), 6).expect("pUSD is within a token's limits");
	let read = PaymentAssetFacts {
		pallet_index: 50,
		token: token.clone(),
		sufficient_where_issued: true,
		sufficient_where_paid: false,
	};
	let chains = PaymentAssetChains::of(&services).expect("the services name a payment asset");
	futures::executor::block_on(async {
		let db = Db::open(core_db_config(directory.path())).await?;
		chains.store_facts(&db, Some(read)).await
	})
	.expect("the facts are kept");

	let pusd = |asset_id: u32, key: &str, is_sufficient: bool| ChainFacts {
		assets: vec![HeldAsset {
			asset_id,
			token: token.clone(),
			pallet: "Assets".to_owned(),
			key: key.to_owned(),
			is_sufficient,
		}],
	};
	assert_eq!(
		[
			before_any_read,
			facts(&services, directory.path()),
			facts(&nightly("restarted"), directory.path()),
			facts(&services, not_a_directory.path()),
		],
		[
			HashMap::new(),
			HashMap::from([
				("nightly-ah".to_owned(), pusd(3, "50000413", true)),
				("nightly-people".to_owned(), pusd(1, "0x010300711704320576c8eb0b", false)),
			]),
			HashMap::new(),
			HashMap::new(),
		]
	);
}
