use std::collections::BTreeMap;

use serde_json::json;

use super::*;
use crate::{
	stack::{AppIds, KeptAsset, ReservedValuesPolicy, Stack, StackError},
	test_support::{TEST_STACK_ID, TEST_STACK_PEOPLE, published_test_descriptor},
};

fn address(byte: u8) -> String {
	format!("0x{}", hex::encode([byte; 20]))
}

/// The test stack's descriptor once `edit` has changed it.
fn descriptor(edit: impl FnOnce(&mut serde_json::Value)) -> Descriptor {
	let mut descriptor = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	edit(&mut descriptor);
	serde_json::from_value(descriptor).expect("a test descriptor parses")
}

/// What the test stack's descriptor names once `edit` has changed it.
fn named(edit: impl FnOnce(&mut serde_json::Value)) -> NamedServices {
	NamedServices::from(&descriptor(edit))
}

/// The test stack's descriptor once `edit` has changed it, held with what it
/// lacks taken from `bundled`.
fn held(edit: impl FnOnce(&mut serde_json::Value), bundled: &NamedServices) -> HeldCopy {
	let descriptor = descriptor(edit);
	let stack = Stack::from_descriptor(
		TEST_STACK_ID.to_owned(),
		&descriptor,
		&ReservedValuesPolicy::default(),
	)
	.expect("the test stack's descriptor names a stack");
	let services = NamedServices::from(&descriptor).filled_from(bundled);
	HeldCopy { descriptor, stack, services, app_ids: AppIds::default() }
}

/// A bundled copy that names everything a host needs.
fn bundled() -> NamedServices {
	named(|descriptor| {
		descriptor["services"] = json!([
			{ "kind": "dub", "urls": ["https://dub.bundled.invalid/"] },
			{ "kind": "turn", "urls": ["https://turn.bundled.invalid/"] },
			{ "kind": "ipfs-gateway", "urls": ["https://ipfs.bundled.invalid/ipfs/"] },
		]);
		descriptor["dotns"] =
			json!({ "registry": address(0xb1), "contentResolver": address(0xb2) });
		descriptor["contracts"] = json!({ "accountDataStore": address(0xb5) });
		descriptor["coinage"] = json!({ "chain": "People", "instance": 3 });
	})
}

/// Features call each service by its role, so one read from another's entry,
/// such as a DUB from the TURN entry, sends the app to the wrong endpoint or
/// contract. Of a service's URLs, the host takes the preferred one.
#[test]
fn each_service_comes_from_its_own_entry() {
	let started_from = held(
		|descriptor| {
			descriptor["services"] = json!([
				{ "kind": "dub", "urls": ["https://dub.test.invalid/", "https://dub-2.test.invalid/"] },
				{ "kind": "turn", "urls": ["https://turn.test.invalid/"] },
				{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/ipfs/"] },
				{ "kind": "hop", "urls": ["https://hop.test.invalid/"] },
			]);
			descriptor["dotns"] = json!({
				"registry": address(0xd1),
				"contentResolver": address(0xd2),
				"resolver": address(0xd3),
			});
			descriptor["contracts"] = json!({ "accountDataStore": address(0xa5) });
			descriptor["coinage"] = json!({ "chain": "People", "instance": 7 });
		},
		&bundled(),
	);

	assert_eq!(
		StackServices::try_from(&started_from),
		Ok(StackServices {
			chains: started_from.host_chains(),
			hop_nodes: vec!["https://hop.test.invalid/".to_owned()],
			dub: "https://dub.test.invalid/".to_owned(),
			turn: "https://turn.test.invalid/".to_owned(),
			ipfs_gateway: "https://ipfs.test.invalid/ipfs/".to_owned(),
			dotns_content_resolver: [0xd2; 20],
			dotns_registry: Some([0xd1; 20]),
			account_data_store: Some([0xa5; 20]),
			coinage_instance: 7,
			payment_asset: None,
		})
	);
}

/// A stored copy can lack what the bundled copy names and the host still has to
/// start, so the gaps come from the bundled copy. The TURN issuer takes the
/// DUB's tokens and a registry names its own deployment's resolvers, so each
/// pair comes from one copy. `AccountDataStore` is optional, so a copy that
/// dropped it keeps it dropped.
#[test]
fn what_the_stored_copy_lacks_comes_from_the_bundled_copy_in_pairs() {
	let stored = held(
		|descriptor| {
			descriptor["services"] =
				json!([{ "kind": "dub", "urls": ["https://dub.stored.invalid/"] }]);
			descriptor["dotns"] = json!({ "registry": address(0x51) });
		},
		&bundled(),
	);

	assert_eq!(
		StackServices::try_from(&stored),
		Ok(StackServices {
			chains: stored.host_chains(),
			hop_nodes: Vec::new(),
			dub: "https://dub.bundled.invalid/".to_owned(),
			turn: "https://turn.bundled.invalid/".to_owned(),
			ipfs_gateway: "https://ipfs.bundled.invalid/ipfs/".to_owned(),
			dotns_content_resolver: [0xb2; 20],
			dotns_registry: Some([0xb1; 20]),
			account_data_store: None,
			coinage_instance: 3,
			payment_asset: None,
		})
	);
}

/// A host cannot start without these, and only a broken build bundles a copy
/// that lacks one, so the failure names what is missing.
#[test]
fn a_service_neither_copy_names_fails_naming_it() {
	let without_ipfs = |descriptor: &mut serde_json::Value| {
		descriptor["services"] = json!([
			{ "kind": "dub", "urls": ["https://dub.test.invalid/"] },
			{ "kind": "turn", "urls": ["https://turn.test.invalid/"] },
		]);
		descriptor["dotns"] = json!({ "contentResolver": address(0xd2) });
		descriptor["coinage"] = json!({ "chain": "People", "instance": 7 });
	};

	assert_eq!(
		StackServices::try_from(&held(without_ipfs, &named(without_ipfs))),
		Err(StackError::MissingService { service: "ipfs-gateway service" })
	);
}

/// A host's own features pay in the asset named by the copy they start from,
/// on the chain that runs Coinage, under the ids the build config gives it.
/// A stored copy that names no Coinage takes that chain from the bundled
/// copy, as it does the Coinage instance.
#[test]
fn the_payment_asset_is_paid_in_on_the_chain_that_runs_coinage() {
	let mut stored = held(
		|descriptor| {
			descriptor["assets"] = json!([
				{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": 7 },
			]);
		},
		&bundled(),
	);
	stored.app_ids = AppIds::try_new(
		BTreeMap::new(),
		BTreeMap::from([("AssetHub".to_owned(), 3), ("People".to_owned(), 1)]),
	)
	.expect("no chain ids to share");

	let services = StackServices::try_from(&stored).expect("the bundled copy fills the rest");
	assert_eq!(
		services.payment_asset,
		Some(PaymentAsset {
			paid: KeptAsset { chain_id: format!("{TEST_STACK_ID}/People"), asset_id: 1 },
			issued: KeptAsset { chain_id: format!("{TEST_STACK_ID}/AssetHub"), asset_id: 3 },
			pallet: "Assets".to_owned(),
			id: 7,
			issuer_para_id: 1000,
		})
	);
}

/// A restart interrupts the user, so a host is asked for one only when
/// something it launched with stops working. An endpoint added or dropped
/// beside one that stays, or a chain the host never knew, waits for its next
/// start.
#[test]
fn a_host_keeps_what_it_launched_with_until_part_of_it_stops_working() {
	let mut launched = StackServices::try_from(&held(|_| {}, &bundled()))
		.expect("the bundled copy names every service");
	launched.chains[0].rpc = vec!["wss://one.invalid".to_owned(), "wss://two.invalid".to_owned()];
	let after = |edit: fn(&mut StackServices)| {
		let mut now = launched.clone();
		edit(&mut now);
		now.still_serves(&launched)
	};

	assert_eq!(
		[
			("nothing changed", after(|_| {})),
			("endpoints reordered", after(|now| now.chains[0].rpc.reverse())),
			(
				"one endpoint replaced",
				after(|now| now.chains[0].rpc[0] = "wss://three.invalid".to_owned()),
			),
			(
				"a chain added",
				after(|now| {
					let mut added = now.chains[0].clone();
					added.chain_id = "another".to_owned();
					now.chains.insert(0, added);
				}),
			),
			(
				"no launch endpoint left",
				after(|now| now.chains[0].rpc = vec!["wss://three.invalid".to_owned()]),
			),
			("a chain restarted", after(|now| now.chains[0].cache_key.push('2'))),
			(
				"a chain dropped",
				after(|now| {
					now.chains.remove(0);
				}),
			),
			("another DUB", after(|now| now.dub = "https://dub.other.invalid/".to_owned())),
		],
		[
			("nothing changed", true),
			("endpoints reordered", true),
			("one endpoint replaced", true),
			("a chain added", true),
			("no launch endpoint left", false),
			("a chain restarted", false),
			("a chain dropped", false),
			("another DUB", false),
		]
	);
}
