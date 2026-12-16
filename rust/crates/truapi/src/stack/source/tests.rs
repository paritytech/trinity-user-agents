use std::collections::BTreeMap;

use trinity_stack::{FetchRequest, Served};

use super::*;
use crate::test_support::{
	TEST_STACK_DUB, TEST_STACK_PEOPLE, TEST_STACK_WIPED_PEOPLE, on_testnet,
	published_test_descriptor, published_test_descriptor_at, redeployed_reserved_test_descriptor,
	refused_for_pinned, reserved_test_descriptor, sign_test_descriptor, stack_status,
	stored_test_record, test_chain, test_light_spec, with_dub, without_bulletin,
};

const START: i64 = 1_800_000_000;

/// A connection opened for People that reached the chain serving its endpoint
/// after a wipe.
const PEOPLE_WIPED: GenesisHashes =
	GenesisHashes { named: TEST_STACK_PEOPLE, answered: TEST_STACK_WIPED_PEOPLE };

fn signed(descriptor: &serde_json::Value) -> Vec<u8> {
	sign_test_descriptor(descriptor).1
}

fn load(bundled: &serde_json::Value, stored: Option<&[u8]>) -> StackSource {
	load_reserving(bundled, stored, ReservedValuesPolicy::default())
}

fn load_reserving(
	bundled: &serde_json::Value,
	stored: Option<&[u8]>,
	reserved_values: ReservedValuesPolicy,
) -> StackSource {
	let (link, bytes) = sign_test_descriptor(bundled);
	let pointer = Pointer::from_link(&link).expect("test link reads");
	StackSource::load(pointer, &bytes, stored, reserved_values, AppIds::default(), START)
		.expect("bundled copy is valid")
}

/// A build that reserves the `testnet` TLD and one more genesis hash.
fn reserving_extras() -> ReservedValuesPolicy {
	ReservedValuesPolicy {
		extra_genesis_hashes: vec![EXTRA_RESERVED_GENESIS],
		extra_tlds: vec!["testnet".to_string()],
		..ReservedValuesPolicy::default()
	}
}

const EXTRA_RESERVED_GENESIS: [u8; 32] = [0xdd; 32];

fn serve(source: &mut StackSource, descriptor: &serde_json::Value, now: i64) -> Option<Vec<u8>> {
	let bytes = signed(descriptor);
	source.fetched(Ok(Served::Document { bytes: &bytes, etag: None }), now)
}

/// [`serve`], with the record it returns stored, as the refresh loop stores
/// it before the host is told of the fetch.
fn serve_stored(
	source: &mut StackSource,
	descriptor: &serde_json::Value,
	now: i64,
) -> Option<Vec<u8>> {
	let record = serve(source, descriptor, now);
	if record.is_some() {
		source.record_stored();
	}
	record
}

fn unreachable() -> StackRefreshOutcome {
	StackRefreshOutcome::Unreachable { reason: "connection refused".to_string() }
}

/// A fetch that failed at `now`.
fn fail(source: &mut StackSource, now: i64) -> Option<Vec<u8>> {
	source.fetched(Err("connection refused".to_string()), now)
}

fn people_gave(answered: [u8; 32]) -> StackMismatch {
	StackMismatch::GenesisHash { role: "People".to_string(), named: TEST_STACK_PEOPLE, answered }
}

/// A stack never waits on its descriptor's server: the bundled copy is enough
/// to start, and the first fetch is only asked for.
#[test]
fn the_bundled_copy_starts_the_stack_and_a_fetch_is_due() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	assert_eq!(
		(source.stack().chains().people, source.status()),
		(TEST_STACK_PEOPLE, stack_status(&bundled, None))
	);
	let request = source.due_fetch(START).expect("a build copy is due at once");
	assert_eq!(
		(request.url.as_str(), request.if_none_match),
		("https://stack.test.invalid/stack.json", None)
	);
	assert_eq!(source.due_fetch(START), None, "one fetch at a time");
}

/// An operator that moves an endpoint publishes a new sequence. Nothing the
/// core built its services from changes, so the host reads the new copy
/// without a restart.
#[test]
fn a_newer_copy_on_the_same_chains_is_used_at_once() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	let newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);

	let record = serve_stored(&mut source, &newer, START);

	assert!(record.is_some(), "the newer copy is stored");
	assert_eq!(source.status(), stack_status(&newer, Some(StackRefreshOutcome::Current)));
}

/// After a wipe the chains have new genesis hashes. The core's services were
/// built on the old ones, so it keeps running on them, tells the host to
/// restart, and starts from the new copy next time.
#[test]
fn a_restarted_stack_is_stored_and_runs_from_the_next_start() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let wiped = published_test_descriptor(2, "second", TEST_STACK_WIPED_PEOPLE);
	let mut source = load(&bundled, None);

	let record = serve(&mut source, &wiped, START).expect("the newer copy is stored");
	source.record_stored();

	assert_eq!(
		(source.stack().chains().people, source.status()),
		(
			TEST_STACK_PEOPLE,
			StackStatus {
				restart_required: true,
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			}
		)
	);
	// An app killed before it restarts gets no second notice. The status at
	// its next start still names the new generation, so the host can tell
	// its cached chain data is for the old chains. The stored copy is the
	// same stack under its own generation.
	let restarted = load(&bundled, Some(&record));
	assert_eq!(
		(
			restarted.stack().chains().people,
			restarted.stack().id(),
			restarted.stack().generation(),
			restarted.status()
		),
		(TEST_STACK_WIPED_PEOPLE, source.stack().id(), "second", stack_status(&wiped, None))
	);
}

/// A new generation on the same genesis hashes still means the chains
/// restarted, so the core asks for a restart rather than switching to it.
#[test]
fn a_new_generation_on_the_same_chains_runs_from_the_next_start() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	serve(&mut source, &published_test_descriptor(2, "second", TEST_STACK_PEOPLE), START)
		.expect("the newer copy is stored");
	source.record_stored();

	assert_eq!(
		(source.stack().generation(), source.status()),
		(
			"first",
			StackStatus {
				restart_required: true,
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			}
		)
	);
}

/// The running stack holds the `accountDataStore` contract the core reads, so
/// a copy that moves it also runs from the next start.
#[test]
fn a_moved_account_data_store_runs_from_the_next_start() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut moved = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	moved["contracts"] =
		serde_json::json!({ "accountDataStore": format!("0x{}", "22".repeat(20)) });
	let mut source = load(&bundled, None);

	serve(&mut source, &moved, START).expect("the newer copy is stored");
	source.record_stored();

	assert_eq!(
		(source.stack().account_data_store(), source.status()),
		(
			None,
			StackStatus {
				restart_required: true,
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			}
		)
	);
}

/// A host's own features take their services at launch and keep them, so a
/// copy that moves one also runs from the next start, when the host takes the
/// new ones. Switching at once would leave the core running a copy whose
/// services the app does not call.
#[test]
fn a_moved_service_runs_from_the_next_start() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut moved = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	moved["services"] =
		serde_json::json!([{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/"] }]);
	let mut source = load(&bundled, None);

	serve(&mut source, &moved, START).expect("the newer copy is stored");
	source.record_stored();

	assert_eq!(
		source.status(),
		StackStatus {
			restart_required: true,
			..stack_status(&bundled, Some(StackRefreshOutcome::Current))
		}
	);
}

/// A host takes the URL a descriptor prefers for each service, so a copy that
/// only adds a fallback changes nothing the host took, and the core switches
/// to it at once.
#[test]
fn a_new_fallback_url_is_used_at_once() {
	let mut bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	bundled["services"] =
		serde_json::json!([{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/"] }]);
	let mut newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	newer["services"] = serde_json::json!([{
		"kind": "ipfs-gateway",
		"urls": ["https://ipfs.test.invalid/", "https://ipfs-2.test.invalid/"],
	}]);
	let mut source = load(&bundled, None);

	serve_stored(&mut source, &newer, START);

	assert_eq!(source.status(), stack_status(&newer, Some(StackRefreshOutcome::Current)));
}

/// A host takes what a copy lacks from the bundled copy, so a newer copy that
/// drops a service the running copy shares with the bundled copy changes
/// nothing the host takes. The core switches to it at once and asks for no
/// restart.
#[test]
fn a_copy_that_drops_a_service_the_bundled_copy_names_is_used_at_once() {
	let mut bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	bundled["services"] =
		serde_json::json!([{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/"] }]);
	let newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	serve_stored(&mut source, &newer, START);

	assert_eq!(source.status(), stack_status(&newer, Some(StackRefreshOutcome::Current)));
}

/// A host told to restart before the record is stored would start from the
/// old copy, fetch the new one and be told to restart again, for as long as
/// the store fails.
#[test]
fn a_restart_is_asked_for_only_once_the_record_is_stored() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let wiped = published_test_descriptor(2, "second", TEST_STACK_WIPED_PEOPLE);
	let mut source = load(&bundled, None);

	let first_record = serve(&mut source, &wiped, START);
	source.record_not_stored("disk full".to_string());
	let after_the_failed_store = source.status().restart_required;
	let second_record = serve(&mut source, &wiped, START + 3600);
	source.record_stored();

	assert_eq!(
		(
			first_record.is_some(),
			after_the_failed_store,
			second_record.is_some(),
			source.status().restart_required
		),
		(true, false, true, true),
		"a later fetch hands the record over again, for a store that failed"
	);
}

/// A failed fetch only delays a change. The core keeps the copy it has and
/// the host can show that the stack is unreachable.
#[test]
fn an_unreachable_server_keeps_the_copy_in_use() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	let record = fail(&mut source, START);

	assert_eq!((record, source.status()), (None, stack_status(&bundled, Some(unreachable()))));
}

/// A signed descriptor without a Bulletin chain passes the descriptor rules
/// but cannot start a host. Storing it would break the next start, so it is
/// refused like any other bad copy.
#[test]
fn a_copy_the_core_cannot_run_is_refused_and_not_stored() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);
	let without_bulletin =
		without_bulletin(published_test_descriptor(2, "first", TEST_STACK_PEOPLE));

	let record = serve(&mut source, &without_bulletin, START);

	assert_eq!(
		(record, source.status()),
		(
			None,
			stack_status(
				&bundled,
				Some(StackRefreshOutcome::Refused {
					reason: "stack has no Bulletin chain".to_string()
				})
			)
		)
	);
}

/// The build's own reserved values hold for every copy it runs, not only the
/// bundled one, so a newer copy that names one is refused and not stored.
#[test]
fn a_refreshed_copy_that_names_an_extra_reserved_value_is_refused() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut on_extra_tld = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	on_extra_tld["tld"] = "testnet".into();
	let on_extra_genesis = published_test_descriptor(2, "first", EXTRA_RESERVED_GENESIS);
	let refused = |reason: String| {
		(None, stack_status(&bundled, Some(StackRefreshOutcome::Refused { reason })))
	};

	assert_eq!(
		[&on_extra_tld, &on_extra_genesis].map(|newer| {
			let mut source = load_reserving(&bundled, None, reserving_extras());
			(serve(&mut source, newer, START), source.status())
		}),
		[
			refused("stack uses the reserved tld testnet, which this build does not allow".into()),
			refused(format!(
				"stack uses the reserved genesis hash 0x{}, which this build does not allow",
				hex::encode(EXTRA_RESERVED_GENESIS)
			)),
		]
	);
}

/// A copy stored before the build reserved one of its values is not run: the
/// bundled copy starts the host. The same record starts a build that does not
/// reserve that value, so the policy alone is what refuses it.
#[test]
fn a_stored_copy_that_names_an_extra_reserved_value_is_ignored() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let (link, _) = sign_test_descriptor(&bundled);
	let pointer = Pointer::from_link(&link).expect("test link reads");
	let on_extra_genesis = published_test_descriptor(2, "first", EXTRA_RESERVED_GENESIS);
	let mut reader = StackReader::new(Refresh::Never);
	let record = reader
		.fetched(
			&pointer,
			Served::Document { bytes: &signed(&on_extra_genesis), etag: None },
			START,
		)
		.expect("the copy passes the descriptor rules")
		.stored
		.expect("a first copy is stored");

	let start_on = |reserved_values| {
		let mut source = load_reserving(&bundled, Some(&record), reserved_values);
		(source.status(), source.due_fetch(START))
	};

	assert_eq!(
		[start_on(reserving_extras()), start_on(ReservedValuesPolicy::default())],
		[
			(stack_status(&bundled, None), bundled_copys_fetch()),
			(stack_status(&on_extra_genesis, None), None),
		],
		"only the policy keeps the stored copy from starting the host"
	);
}

/// A fresh install starts from the bundled copy, so a build whose policy
/// refuses that copy cannot run there. A device that holds a newer stored copy
/// is refused the same way, so the mistake shows the first time the build
/// runs anywhere rather than only on new installs.
#[test]
fn a_bundled_copy_the_policy_refuses_fails_the_start_with_or_without_a_stored_copy() {
	let bundled = published_test_descriptor(1, "first", EXTRA_RESERVED_GENESIS);
	let (link, bytes) = sign_test_descriptor(&bundled);
	let pointer = Pointer::from_link(&link).expect("test link reads");
	let newer = stored_test_record(&published_test_descriptor(2, "first", TEST_STACK_PEOPLE), 0);

	let start = |stored, reserved_values| {
		StackSource::load(
			pointer.clone(),
			&bytes,
			stored,
			reserved_values,
			AppIds::default(),
			START,
		)
		.err()
	};
	let refused = || Some(StackError::ReservedGenesis { genesis_hash: EXTRA_RESERVED_GENESIS });

	assert_eq!(
		[
			start(None, reserving_extras()),
			start(Some(newer.as_slice()), reserving_extras()),
			start(Some(newer.as_slice()), ReservedValuesPolicy::default()),
		],
		[refused(), refused(), None],
		"the policy refuses the bundled copy on any device, and the stored copy is one it takes"
	);
}

/// A copy the core refuses must not become the copy the reader judges fetches
/// against, or the corrected descriptor at the same `sequence` would be
/// refused as a conflict.
#[test]
fn a_refused_copy_does_not_stand_in_the_way_of_the_corrected_one() {
	let corrected = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	let refused = [without_bulletin(corrected.clone()), on_testnet(corrected.clone())];

	let fetched = refused.map(|copy| {
		let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
		let refusal = serve(&mut source, &copy, START);
		let record = serve_stored(&mut source, &corrected, START + 3600);
		(refusal, record.is_some(), source.status())
	});

	let taken = (None, true, stack_status(&corrected, Some(StackRefreshOutcome::Current)));
	assert_eq!(fetched, [taken.clone(), taken]);
}

/// While a host rebuilds its runtime, the old and the new one can both
/// refresh. The slower one must not store an older copy over a newer one, or
/// the next start would go back to chains that no longer exist.
#[test]
fn a_record_never_replaces_a_newer_one() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	let record_of = |sequence| {
		let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
		serve(&mut source, &published_test_descriptor(sequence, "first", TEST_STACK_PEOPLE), START)
			.expect("a newer copy is stored")
	};
	let record =
		serve(&mut source, &published_test_descriptor(2, "first", TEST_STACK_PEOPLE), START)
			.expect("a newer copy is stored");
	let check = source.replace_check(&record);

	assert_eq!(
		[
			check.replaces(&record_of(3)),
			check.replaces(&record_of(2)),
			check.replaces(b"not a record")
		],
		[false, true, true]
	);
}

/// A lower `sequence` under the stack's key is an old copy served again. It
/// must not take the stack back to chains that no longer exist.
#[test]
fn an_older_copy_is_refused() {
	let bundled = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	let record =
		serve(&mut source, &published_test_descriptor(1, "first", TEST_STACK_WIPED_PEOPLE), START);

	assert_eq!(
		(record, source.status()),
		(
			None,
			stack_status(
				&bundled,
				Some(StackRefreshOutcome::Refused { reason: "rollback".to_string() })
			)
		)
	);
}

/// The first fetch of a core running its bundled copy: due at once, with no
/// `ETag`.
fn bundled_copys_fetch() -> Option<FetchRequest> {
	Some(FetchRequest {
		url: "https://stack.test.invalid/stack.json".to_string(),
		if_none_match: None,
	})
}

/// A record written by another core version or another build may hold a copy
/// this core refuses. The bundled copy starts the host and is fetched at once,
/// though the record is fresh.
#[test]
fn a_stored_copy_the_core_refuses_is_ignored() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	let refused = [without_bulletin(newer.clone()), on_testnet(newer)];

	let started = refused.map(|copy| {
		let mut source = load(&bundled, Some(&stored_test_record(&copy, START)));
		(source.status(), source.due_fetch(START))
	});

	let from_bundled = (stack_status(&bundled, None), bundled_copys_fetch());
	assert_eq!(started, [from_bundled.clone(), from_bundled]);
}

/// A `304 Not Modified` tells the core its copy is current. Sending an ignored
/// record's `ETag` would get that answer for the bundled copy.
#[test]
fn an_ignored_records_etag_is_not_sent() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	let fetched_long_ago = START - 2 * 3600;
	let ignored = [without_bulletin(newer.clone()), on_testnet(newer)];

	assert_eq!(
		ignored.map(|ignored| {
			let record = stored_test_record(&ignored, fetched_long_ago);
			load(&bundled, Some(&record)).due_fetch(START)
		}),
		[bundled_copys_fetch(), bundled_copys_fetch()]
	);
}

/// A key that signs the descriptor of a stack allowed reserved values must
/// not be able to name other dotNS contracts or another chain for its hosts.
/// The build's copy decides both, so such a copy is refused on every fetch
/// and never stored, and the core keeps the copy it holds.
#[test]
fn a_reserved_stacks_refresh_that_changes_dotns_or_a_chain_is_refused_and_not_stored() {
	let mut moved_endpoint = reserved_test_descriptor(2);
	test_chain(&mut moved_endpoint, "People")["rpc"] =
		serde_json::json!(["wss://moved.test.invalid"]);
	let mut wiped = reserved_test_descriptor(3);
	wiped["generation"] = "second".into();
	test_chain(&mut wiped, "People")["genesisHash"] =
		format!("0x{}", hex::encode(TEST_STACK_WIPED_PEOPLE)).into();
	let refused_copies =
		[(redeployed_reserved_test_descriptor(3), "dotns"), (wiped, "a chain's genesisHash")];

	assert_eq!(
		refused_copies.clone().map(|(copy, _)| {
			let mut source =
				load_reserving(&reserved_test_descriptor(1), None, ReservedValuesPolicy::ALLOWED);
			let held = serve_stored(&mut source, &moved_endpoint, START);
			let refusals = [START + 3600, START + 7200]
				.map(|now| (serve(&mut source, &copy, now), source.status()));
			(held.is_some(), refusals)
		}),
		refused_copies.map(|(_, field)| {
			let refused = (None, stack_status(&moved_endpoint, refused_for_pinned(field)));
			(true, [refused.clone(), refused])
		})
	);
}

/// A stack allowed reserved values can name a new `generation` while no
/// pinned field changes. `generation` is not pinned, so the stack follows it
/// the way any stack follows a restart of its chains.
#[test]
fn a_reserved_stack_follows_a_new_generation_with_no_pinned_field_changed() {
	let bundled = reserved_test_descriptor(1);
	let mut regenerated = reserved_test_descriptor(2);
	regenerated["generation"] = "second".into();
	let mut source = load_reserving(&bundled, None, ReservedValuesPolicy::ALLOWED);

	let record = serve(&mut source, &regenerated, START).expect("the newer copy is stored");
	source.record_stored();
	let restarted = load_reserving(&bundled, Some(&record), ReservedValuesPolicy::ALLOWED);

	assert_eq!(
		(source.status(), restarted.status()),
		(
			StackStatus {
				restart_required: true,
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			},
			stack_status(&regenerated, None)
		)
	);
}

/// A record may hold a copy that differs from the build's in a pinned field,
/// such as one written by another build of the app. The bundled copy starts
/// the host and is fetched at once although the record was fetched a moment
/// ago, and the published copy the record came from is refused when it is
/// fetched.
#[test]
fn a_reserved_stacks_stored_copy_that_changes_a_pinned_field_is_ignored() {
	let bundled = reserved_test_descriptor(1);
	let record = stored_test_record(&redeployed_reserved_test_descriptor(2), 0);

	let mut source = load_reserving(&bundled, Some(&record), ReservedValuesPolicy::ALLOWED);
	let at_start = (source.status(), source.due_fetch(START));
	let fetched = serve(&mut source, &redeployed_reserved_test_descriptor(2), START);

	assert_eq!(
		(at_start, fetched, source.status()),
		(
			(stack_status(&bundled, None), bundled_copys_fetch()),
			None,
			stack_status(&bundled, refused_for_pinned("dotns"))
		)
	);
}

/// An operator publishes fresher light specs from time to time. A stack
/// allowed reserved values takes such a copy, stores it and follows the rest
/// of it, such as a moved endpoint, but runs the light specs its build ships,
/// the relay's and a parachain's alike, also after a restart from the stored
/// copy.
#[test]
fn a_reserved_stack_takes_fresher_light_specs_and_runs_its_bundled_ones() {
	let bundled = reserved_test_descriptor(1);
	let runs = {
		let mut copy = reserved_test_descriptor(2);
		test_chain(&mut copy, "People")["rpc"] = serde_json::json!(["wss://moved.test.invalid"]);
		copy
	};
	let mut fresher = runs.clone();
	test_chain(&mut fresher, "Relay")["lightSpec"] = test_light_spec(0xee);
	test_chain(&mut fresher, "People")["lightSpec"] = test_light_spec(0xef);
	let mut source = load_reserving(&bundled, None, ReservedValuesPolicy::ALLOWED);

	let record = serve_stored(&mut source, &fresher, START).expect("the fresher copy is stored");
	let restarted = load_reserving(&bundled, Some(&record), ReservedValuesPolicy::ALLOWED);

	assert_eq!(
		(source.status(), restarted.status()),
		(stack_status(&runs, Some(StackRefreshOutcome::Current)), stack_status(&runs, None))
	);
}

/// Two builds with different bundled copies can share one store, such as two
/// deployments of one web app, and each ignores the other's record. A build
/// still running on its own record stores that copy again without its `ETag`
/// after a refused or failed fetch. That must not put its copy back over the
/// record of the build that takes the published copy, which would then start
/// from its bundled copy and fetch the whole descriptor again.
#[test]
fn a_record_rewritten_without_its_etag_replaces_no_record_the_build_ignores() {
	let old = reserved_test_descriptor(1);
	let new = redeployed_reserved_test_descriptor(2);
	let old_record = stored_test_record(&old, START);
	let new_record = stored_test_record(&new, START);
	let old_build = || load_reserving(&old, Some(&old_record), ReservedValuesPolicy::ALLOWED);
	let (mut refused, mut failed) = (old_build(), old_build());
	let rewritten = [
		(serve(&mut refused, &new, START + 3600), refused),
		(fail(&mut failed, START + 3600), failed),
	];

	assert_eq!(
		rewritten.map(|(record, old_build)| {
			let record = record.expect("the copy is stored without its ETag");
			let check = old_build.replace_check(&record);
			[check.replaces(&new_record), check.replaces(&old_record)]
		}),
		[[false, true], [false, true]]
	);
}

/// A stack without reserved values follows its operator: a redeployed
/// contract reaches its hosts at once, without a new build.
#[test]
fn a_stack_without_reserved_values_follows_a_redeployed_contract() {
	let on_paseo = |mut descriptor: serde_json::Value| {
		descriptor["tld"] = "paseo".into();
		descriptor
	};
	let redeployed = on_paseo(redeployed_reserved_test_descriptor(2));
	let mut source = load(&on_paseo(reserved_test_descriptor(1)), None);

	let record = serve_stored(&mut source, &redeployed, START);

	assert_eq!(
		(record.is_some(), source.status()),
		(true, stack_status(&redeployed, Some(StackRefreshOutcome::Current)))
	);
}

/// The descriptor's server sees one request an hour from each core, and a
/// host can still ask for one sooner.
#[test]
fn a_fetch_is_due_an_hour_after_the_last_one() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	source.due_fetch(START).expect("a build copy is due at once");
	serve(&mut source, &published_test_descriptor(2, "first", TEST_STACK_PEOPLE), START);

	assert_eq!(source.due_fetch(START + 3599), None);
	assert!(source.forced_fetch(START + 3599).is_some(), "a host may ask sooner");
	let _no_record = fail(&mut source, START + 3599);
	assert_eq!(source.due_fetch(START + 3599 + 3599), None, "a failed fetch also waits an hour");
	assert!(source.due_fetch(START + 3599 + 3600).is_some());
}

/// The refresh loop sleeps for as long as this says. An answer that came
/// early would make it spin, and one that came late would delay a wipe.
#[test]
fn the_wait_for_the_next_fetch_counts_down_to_the_hour() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	let before_first_fetch = source.next_fetch_in(START);
	source.due_fetch(START).expect("a build copy is due at once");
	let while_fetching = source.next_fetch_in(START);
	serve(&mut source, &published_test_descriptor(2, "first", TEST_STACK_PEOPLE), START);

	assert_eq!(
		[
			before_first_fetch,
			while_fetching,
			source.next_fetch_in(START + 600),
			source.next_fetch_in(START + 3600),
		],
		[Some(Duration::ZERO), None, Some(Duration::from_mins(50)), Some(Duration::ZERO)]
	);
}

/// A copy past `validUntil` or `expiresAt` still runs. The host is told, so
/// it can show the stack as stale or shut down.
#[test]
fn a_stale_or_expired_copy_is_reported() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	let mut newer = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	newer["validUntil"] = (START - 10).into();
	newer["expiresAt"] = (START + 10).into();

	serve_stored(&mut source, &newer, START);
	let stale = source.status();
	let _no_record = fail(&mut source, START + 10);

	assert_eq!(
		[stale, source.status()],
		[
			StackStatus { stale: true, ..stack_status(&newer, Some(StackRefreshOutcome::Current)) },
			StackStatus { stale: true, expired: true, ..stack_status(&newer, Some(unreachable())) },
		]
	);
}

/// A copy the core fetched at [`START`], and the source that holds it.
fn fetched_at_start() -> (serde_json::Value, StackSource) {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);
	source.due_fetch(START).expect("a build copy is due at once");
	serve_stored(&mut source, &bundled, START);
	(bundled, source)
}

/// After a wipe the node behind People's endpoint serves a new chain. The
/// host is told which chain it is. The operator publishes the new genesis
/// hashes with the wipe, so the descriptor is fetched once the copy is five
/// minutes old rather than an hour.
#[test]
fn a_chain_that_gave_a_different_genesis_hash_is_reported_and_brings_the_fetch_forward() {
	let (bundled, mut source) = fetched_at_start();
	let hourly = source.next_fetch_in(START + 60);

	let listing = source.chain_answered(PEOPLE_WIPED);

	assert_eq!(
		(
			listing,
			source.status(),
			hourly,
			source.next_fetch_in(START + 60),
			source.due_fetch(START + 299),
			source.due_fetch(START + 300).is_some(),
		),
		(
			Listing::Listed(people_gave(TEST_STACK_WIPED_PEOPLE)),
			StackStatus {
				mismatches: vec![people_gave(TEST_STACK_WIPED_PEOPLE)],
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			},
			Some(Duration::from_mins(59)),
			Some(Duration::from_mins(4)),
			None,
			true,
		)
	);
}

/// An operator may publish the new descriptor some time after the wipe. A
/// single fetch would leave the chain out of use until the hourly one, so
/// the descriptor is asked for every five minutes while the chain is wrong.
#[test]
fn a_chain_that_stays_wrong_is_asked_about_every_five_minutes() {
	let (bundled, mut source) = fetched_at_start();
	source.chain_answered(PEOPLE_WIPED);
	source.due_fetch(START + 300).expect("the copy is five minutes old");

	serve(&mut source, &bundled, START + 300);

	assert_eq!(
		[source.next_fetch_in(START + 300), source.next_fetch_in(START + 600)],
		[Some(Duration::from_mins(5)), Some(Duration::ZERO)]
	);
}

/// A copy that only moves a service waits for the next start too, but the
/// chain is still wrong on that copy. Fetching every five minutes goes on, so
/// the copy with the new genesis hash can be stored before the host restarts
/// and one restart brings both.
#[test]
fn a_copy_that_only_moves_a_service_keeps_the_fetch_every_five_minutes_while_a_chain_is_wrong() {
	let (_, mut source) = fetched_at_start();
	source.chain_answered(PEOPLE_WIPED);
	source.due_fetch(START + 300).expect("the copy is five minutes old");
	let mut moved = published_test_descriptor(2, "first", TEST_STACK_PEOPLE);
	moved["services"] =
		serde_json::json!([{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/"] }]);

	serve_stored(&mut source, &moved, START + 300).expect("the newer copy is stored");

	assert_eq!(
		(source.status().restart_required, source.next_fetch_in(START + 300)),
		(true, Some(Duration::from_mins(5)))
	);
}

/// A stack allowed reserved values has its genesis hashes pinned, so the copy
/// its operator publishes after a wipe is refused on every fetch and only a
/// new build takes it. Asking for it every five minutes would go on for as
/// long as the runtime lives.
#[test]
fn a_wiped_pinned_stack_is_asked_about_hourly_once_its_new_copy_is_refused() {
	let bundled = reserved_test_descriptor(1);
	let mut wiped = reserved_test_descriptor(2);
	test_chain(&mut wiped, "People")["genesisHash"] =
		format!("0x{}", hex::encode(TEST_STACK_WIPED_PEOPLE)).into();
	let mut source = load_reserving(&bundled, None, ReservedValuesPolicy::ALLOWED);
	source.due_fetch(START).expect("a build copy is due at once");
	serve_stored(&mut source, &bundled, START);
	source.chain_answered(PEOPLE_WIPED);
	let before_the_refusal = source.next_fetch_in(START + 60);

	source.due_fetch(START + 300).expect("the copy is five minutes old");
	serve(&mut source, &wiped, START + 300);
	let after_the_refusal = source.next_fetch_in(START + 300);
	serve_stored(&mut source, &bundled, START + 3900);

	assert_eq!(
		[before_the_refusal, after_the_refusal, source.next_fetch_in(START + 3900)],
		[240, 3600, 300].map(|seconds| Some(Duration::from_secs(seconds)))
	);
}

/// A copy signed with the stack's key that changes a pin is either a wipe the
/// build cannot follow or a stolen key. The status shows it only to a host
/// that reads it, so the refusal also reaches the host's log sink.
#[test]
fn a_signed_copy_that_changes_a_pin_is_logged_as_a_warning() {
	let bundled = reserved_test_descriptor(1);
	let mut wiped = reserved_test_descriptor(2);
	test_chain(&mut wiped, "People")["genesisHash"] =
		format!("0x{}", hex::encode(TEST_STACK_WIPED_PEOPLE)).into();
	let mut source = load_reserving(&bundled, None, ReservedValuesPolicy::ALLOWED);

	let lines = crate::logging::testing::host_sink_lines(|| {
		let _ = serve(&mut source, &wiped, START);
	});

	assert_eq!(
		lines,
		["truapi.tracing.warn truapi::stack::source: refused a copy of the stack \
		  descriptor: stack descriptor changes a chain's genesisHash, which its first copy pins; \
		  if its operator did not publish it, the stack's key or server is compromised"]
	);
}

/// After a wipe of a pinned stack its server keeps serving the new copy, and
/// the core refuses it on every hourly fetch until a new build ships it.
/// Warning each time would send every host the same line once an hour, so
/// the core warns once per copy, and again for another copy that changes a
/// pin, such as one a stolen key signs later.
#[test]
fn a_refused_copy_is_warned_about_once() {
	let bundled = reserved_test_descriptor(1);
	let mut wiped = reserved_test_descriptor(2);
	test_chain(&mut wiped, "People")["genesisHash"] =
		format!("0x{}", hex::encode(TEST_STACK_WIPED_PEOPLE)).into();
	let redeployed = redeployed_reserved_test_descriptor(3);
	let mut source = load_reserving(&bundled, None, ReservedValuesPolicy::ALLOWED);
	let warning = |field: &str| {
		format!(
			"truapi.tracing.warn truapi::stack::source: refused a copy of the stack \
			 descriptor: stack descriptor changes {field}, which its first copy pins; if its \
			 operator did not publish it, the stack's key or server is compromised"
		)
	};

	let lines = crate::logging::testing::host_sink_lines(|| {
		for (copy, now) in [(&wiped, START), (&wiped, START + 3600), (&redeployed, START + 7200)] {
			let _ = serve(&mut source, copy, now);
		}
	});

	assert_eq!(lines, [warning("a chain's genesisHash"), warning("dotns")]);
}

/// Every connection to a wiped chain gets a wrong answer, the core's services
/// retry their connections, and a broken endpoint may give a new hash each
/// time. None of that reaches the descriptor's server more than once in
/// five minutes.
#[test]
fn wrong_answers_do_not_bring_a_fetch_sooner_than_five_minutes() {
	let (_bundled, mut source) = fetched_at_start();

	let answers = [TEST_STACK_WIPED_PEOPLE, TEST_STACK_WIPED_PEOPLE, TEST_STACK_PEOPLE, [0x55; 32]];
	let listings = answers.map(|answered| {
		source.chain_answered(GenesisHashes { named: TEST_STACK_PEOPLE, answered })
	});

	assert_eq!(
		(listings, source.due_fetch(START + 299), source.status().mismatches),
		(
			[
				Listing::Listed(people_gave(TEST_STACK_WIPED_PEOPLE)),
				Listing::Unchanged,
				Listing::Cleared,
				Listing::Listed(people_gave([0x55; 32])),
			],
			None,
			vec![people_gave([0x55; 32])]
		)
	);
}

/// A wipe restarts every chain of a stack, and their connections answer in
/// any order and more than once. The host is shown each chain once, in the
/// descriptor's order and with the hash it gave last, and a chain that
/// answers as named again leaves the others listed.
#[test]
fn chains_that_restarted_together_are_each_listed_once_in_the_descriptors_order() {
	let (_bundled, mut source) = fetched_at_start();
	let (asset_hub, bulletin) = ([0xcc; 32], [0xbb; 32]);
	let gave = |role: &str, named, answered| StackMismatch::GenesisHash {
		role: role.to_string(),
		named,
		answered,
	};

	source.chain_answered(GenesisHashes { named: bulletin, answered: [0xb1; 32] });
	source.chain_answered(PEOPLE_WIPED);
	source.chain_answered(GenesisHashes { named: asset_hub, answered: [0xc1; 32] });
	let listing = source.chain_answered(GenesisHashes { named: bulletin, answered: [0xb2; 32] });
	let all_wrong = source.status().mismatches;
	source.chain_answered(GenesisHashes { named: asset_hub, answered: asset_hub });

	assert_eq!(
		(listing, all_wrong, source.status().mismatches),
		(
			Listing::Listed(gave("Bulletin", bulletin, [0xb2; 32])),
			vec![
				gave("AssetHub", asset_hub, [0xc1; 32]),
				people_gave(TEST_STACK_WIPED_PEOPLE),
				gave("Bulletin", bulletin, [0xb2; 32]),
			],
			vec![people_gave(TEST_STACK_WIPED_PEOPLE), gave("Bulletin", bulletin, [0xb2; 32])],
		)
	);
}

/// The core logs a mismatch as it lists it, and a native host is handed that
/// warning as text. It has to say which chain and give both hashes.
#[test]
fn a_mismatch_reads_as_the_warning_the_core_logs() {
	assert_eq!(
		people_gave(TEST_STACK_WIPED_PEOPLE).to_string(),
		format!(
			"the People chain gave genesis hash 0x{}, not 0x{}",
			"a9".repeat(32),
			"a1".repeat(32)
		)
	);
}

/// A host may serve chains the stack does not name, such as another network
/// a product asks for. Fetching the stack's descriptor again would tell
/// nothing about them.
#[test]
fn a_chain_outside_the_stack_is_not_the_stacks_mismatch() {
	let (bundled, mut source) = fetched_at_start();

	let listing = source.chain_answered(GenesisHashes { named: [0x77; 32], answered: [0x78; 32] });

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Unchanged,
			stack_status(&bundled, Some(StackRefreshOutcome::Current)),
			Some(Duration::from_hours(1))
		)
	);
}

/// One node behind an endpoint may lag a wipe while the others do not. Once
/// a connection reaches the chain the descriptor names, the host stops
/// showing the chain as wrong and the descriptor is fetched hourly again.
#[test]
fn a_chain_that_gives_its_own_genesis_hash_again_is_no_longer_reported() {
	let (bundled, mut source) = fetched_at_start();
	source.chain_answered(PEOPLE_WIPED);

	let listing = source
		.chain_answered(GenesisHashes { named: TEST_STACK_PEOPLE, answered: TEST_STACK_PEOPLE });

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Cleared,
			stack_status(&bundled, Some(StackRefreshOutcome::Current)),
			Some(Duration::from_hours(1))
		)
	);
}

/// The published descriptor follows the wipe, so the host is told to restart.
/// Until it does, the core still runs the old chain, which still answers
/// wrong. The sooner fetches have brought what they were for, so the
/// descriptor's server is asked hourly again.
#[test]
fn a_mismatch_stays_reported_until_the_restart_the_newer_copy_asks_for() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);
	source.chain_answered(PEOPLE_WIPED);
	source.due_fetch(START).expect("a build copy is due at once");

	serve(&mut source, &published_test_descriptor(2, "second", TEST_STACK_WIPED_PEOPLE), START)
		.expect("the newer copy is stored");
	let before_it_is_stored = source.next_fetch_in(START);
	source.record_stored();

	assert_eq!(
		(source.status(), before_it_is_stored, source.next_fetch_in(START)),
		(
			StackStatus {
				restart_required: true,
				mismatches: vec![people_gave(TEST_STACK_WIPED_PEOPLE)],
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			},
			Some(Duration::from_mins(5)),
			Some(Duration::from_hours(1)),
		)
	);
}

fn suffix_is(answered: &str) -> StackMismatch {
	StackMismatch::NetworkSuffix { named: "paseo".to_string(), answered: answered.to_string() }
}

/// An identity derived under the `tld` does not match one under People's
/// suffix, so the host is told both values. Nothing is refused over a suffix,
/// so the descriptor's server is not asked any sooner.
#[test]
fn a_people_suffix_that_is_not_the_tld_is_reported() {
	let (bundled, mut source) = fetched_at_start();

	let listing = source.people_suffix_answered(b"testnet");

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Listed(suffix_is("testnet")),
			StackStatus {
				mismatches: vec![suffix_is("testnet")],
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			},
			Some(Duration::from_hours(1)),
		)
	);
}

/// The warning a native host is handed for a suffix has to give both values.
#[test]
fn a_suffix_mismatch_reads_as_the_warning_the_core_logs() {
	assert_eq!(
		suffix_is("testnet").to_string(),
		r#"People's NetworkSuffix is "testnet", not the stack's tld "paseo""#
	);
}

/// A suffix that is the `tld` with a byte that does not print, such as
/// `paseo\0`, would read as the `tld` itself, and the host could not tell what
/// is wrong. Such a byte is escaped in the entry and in the warning.
#[test]
fn a_suffix_that_differs_from_the_tld_only_in_a_byte_that_does_not_print_reads_differently() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);

	let shown = [b"paseo\0".as_slice(), b"paseo\n"].map(|answered| {
		source.people_suffix_answered(answered);
		let mismatches = source.status().mismatches;
		mismatches
			.into_iter()
			.map(|wrong| (wrong.to_string(), wrong))
			.collect::<Vec<_>>()
	});

	assert_eq!(
		shown,
		[
			vec![(
				r#"People's NetworkSuffix is "paseo\x00", not the stack's tld "paseo""#.to_string(),
				suffix_is(r"paseo\x00"),
			)],
			vec![(
				r#"People's NetworkSuffix is "paseo\n", not the stack's tld "paseo""#.to_string(),
				suffix_is(r"paseo\n"),
			)],
		]
	);
}

/// The usual answer is the stack's own `tld`, and it changes nothing the host
/// is told.
#[test]
fn a_people_suffix_equal_to_the_tld_is_not_reported() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);

	let listing = source.people_suffix_answered(b"paseo");

	assert_eq!((listing, source.status()), (Listing::Unchanged, stack_status(&bundled, None)));
}

/// Every allowance flow reads the suffix again. Once People gives the `tld`,
/// as after its operator corrected it, the host stops showing it as wrong.
#[test]
fn a_people_suffix_read_as_the_tld_later_is_no_longer_reported() {
	let bundled = published_test_descriptor(1, "first", TEST_STACK_PEOPLE);
	let mut source = load(&bundled, None);
	source.people_suffix_answered(b"testnet");

	let listing = source.people_suffix_answered(b"paseo");

	assert_eq!((listing, source.status()), (Listing::Cleared, stack_status(&bundled, None)));
}

/// Every allowance flow reads the suffix again, so the same wrong answer
/// comes back each time. Only a different one is news to the host.
#[test]
fn a_wrong_people_suffix_read_again_changes_nothing_until_it_differs() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);
	source.people_suffix_answered(b"testnet");

	let again = source.people_suffix_answered(b"testnet");
	let another = source.people_suffix_answered(b"other");

	assert_eq!(
		(again, another, source.status().mismatches),
		(Listing::Unchanged, Listing::Listed(suffix_is("other")), vec![suffix_is("other")])
	);
}

/// A host shows the chains it must keep off first, then the suffix, and the
/// status crosses to hosts as text whatever bytes People stores.
#[test]
fn the_suffix_is_listed_after_the_chains_and_as_text() {
	let mut source = load(&published_test_descriptor(1, "first", TEST_STACK_PEOPLE), None);

	source.people_suffix_answered(&[0xff, b'x']);
	source.chain_answered(PEOPLE_WIPED);

	assert_eq!(
		source.status().mismatches,
		vec![people_gave(TEST_STACK_WIPED_PEOPLE), suffix_is(r"\xffx")]
	);
}

/// The account the test DUB gives as its attester.
const ATTESTER: [u8; 32] = [0xa7; 32];

/// The test DUB's entry once People held no attestations for its attester.
fn unattested(dub: &str) -> StackMismatch {
	StackMismatch::DubAttester { dub: dub.to_string(), attester: ATTESTER }
}

/// A stack on [`TEST_STACK_DUB`] whose bundled copy the core has just fetched
/// again, as [`fetched_at_start`] does.
fn fetched_with_a_dub() -> (serde_json::Value, StackSource) {
	let bundled =
		with_dub(published_test_descriptor(1, "first", TEST_STACK_PEOPLE), TEST_STACK_DUB);
	let mut source = load(&bundled, None);
	source.due_fetch(START).expect("a build copy is due at once");
	serve_stored(&mut source, &bundled, START);
	(bundled, source)
}

/// After a People wipe, People refuses the usernames the DUB attests until
/// the DUB is attested again. The host shows that, and the core fetches every
/// five minutes in case the operator publishes a copy with another DUB.
#[test]
fn an_unattested_dub_is_reported_and_brings_the_fetch_forward() {
	let (bundled, mut source) = fetched_with_a_dub();

	let listing = source.dub_attester_answered(ATTESTER, 0);

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Listed(unattested(TEST_STACK_DUB)),
			StackStatus {
				mismatches: vec![unattested(TEST_STACK_DUB)],
				..stack_status(&bundled, Some(StackRefreshOutcome::Current))
			},
			Some(Duration::from_mins(5)),
		)
	);
}

/// An attested DUB changes neither the status nor when the core fetches.
#[test]
fn an_attested_dub_is_not_reported() {
	let (bundled, mut source) = fetched_with_a_dub();

	let listing = source.dub_attester_answered(ATTESTER, 1);

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Unchanged,
			stack_status(&bundled, Some(StackRefreshOutcome::Current)),
			Some(Duration::from_hours(1)),
		)
	);
}

/// Once the DUB is attested again, the host stops showing it and the core goes
/// back to hourly fetches.
#[test]
fn a_dub_attested_again_is_no_longer_reported() {
	let (bundled, mut source) = fetched_with_a_dub();
	source.dub_attester_answered(ATTESTER, 0);

	let listing = source.dub_attester_answered(ATTESTER, 3);

	assert_eq!(
		(listing, source.status(), source.next_fetch_in(START)),
		(
			Listing::Cleared,
			stack_status(&bundled, Some(StackRefreshOutcome::Current)),
			Some(Duration::from_hours(1)),
		)
	);
}

/// The sooner fetches look for a copy with another DUB. Once one waits for the
/// next start, the host is told to restart and fetches go back to hourly. A
/// copy that only moves another service keeps them five minutes apart.
#[test]
fn only_a_waiting_copy_that_names_another_dub_ends_the_sooner_fetches() {
	let (_, mut source) = fetched_with_a_dub();
	source.dub_attester_answered(ATTESTER, 0);
	let mut other_service = with_dub(published_test_descriptor_at(2), TEST_STACK_DUB);
	other_service["services"].as_array_mut().expect("services is an array").push(
		serde_json::json!({ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/"] }),
	);
	let another_dub = with_dub(published_test_descriptor_at(3), "https://dub2.test.invalid/");

	let waits = [other_service, another_dub].map(|copy| {
		source.forced_fetch(START).expect("no fetch is out");
		serve_stored(&mut source, &copy, START).expect("the newer copy is stored");
		(source.status().restart_required, source.next_fetch_in(START))
	});

	assert_eq!(
		waits,
		[(true, Some(Duration::from_mins(5))), (true, Some(Duration::from_hours(1)))]
	);
}

/// With no DUB in the copy, an answer about one changes nothing.
#[test]
fn a_stack_that_names_no_dub_reports_none() {
	let (bundled, mut source) = fetched_at_start();

	let listing = source.dub_attester_answered(ATTESTER, 0);

	assert_eq!(
		(listing, source.status()),
		(Listing::Unchanged, stack_status(&bundled, Some(StackRefreshOutcome::Current)))
	);
}

/// Hosts show the chains to keep off first, then the suffix, then the DUB. A
/// native host logs the DUB's entry as its warning text.
#[test]
fn the_dub_is_listed_last_and_reads_as_the_warning_the_core_logs() {
	let (_, mut source) = fetched_with_a_dub();

	source.dub_attester_answered(ATTESTER, 0);
	source.people_suffix_answered(b"testnet");
	source.chain_answered(PEOPLE_WIPED);

	let mismatches = source.status().mismatches;
	let warning = mismatches.last().map(ToString::to_string);
	assert_eq!(
		(mismatches, warning),
		(
			vec![
				people_gave(TEST_STACK_WIPED_PEOPLE),
				suffix_is("testnet"),
				unattested(TEST_STACK_DUB)
			],
			Some(format!(
				"the DUB at {TEST_STACK_DUB} gave attester 0x{}, which holds no attestations on People",
				hex::encode(ATTESTER)
			)),
		)
	);
}

/// `descriptor` naming every service and contract a native host's own
/// features take at launch.
fn with_services(mut descriptor: serde_json::Value) -> serde_json::Value {
	descriptor["services"] = serde_json::json!([
		{ "kind": "dub", "urls": ["https://dub.test.invalid/"] },
		{ "kind": "turn", "urls": ["https://turn.test.invalid/"] },
		{ "kind": "ipfs-gateway", "urls": ["https://ipfs.test.invalid/ipfs/"] },
	]);
	descriptor["dotns"] =
		serde_json::json!({ "contentResolver": format!("0x{}", hex::encode([0xd2; 20])) });
	descriptor["coinage"] = serde_json::json!({ "chain": "People", "instance": 3 });
	descriptor
}

/// A copy that only changes the payment asset runs at once, like one that
/// only moves a chain's endpoints, because the core reads the asset only for
/// a native host's own features, from the services they took at launch. That
/// host is told to restart to take the new asset, and a host that took none
/// is not.
#[test]
fn a_changed_payment_asset_asks_only_a_host_held_to_its_launch_services_to_restart() {
	let paying_in = |sequence, asset_id: u32| {
		let mut descriptor =
			with_services(published_test_descriptor(sequence, "first", TEST_STACK_PEOPLE));
		descriptor["assets"] = serde_json::json!([
			{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": asset_id },
		]);
		descriptor
	};
	let bundled = paying_in(1, 7);
	let changed = paying_in(2, 8);
	let load_paying = || {
		let (link, bytes) = sign_test_descriptor(&bundled);
		let pointer = Pointer::from_link(&link).expect("test link reads");
		let app_ids = AppIds {
			payment_asset: BTreeMap::from([("AssetHub".to_owned(), 3), ("People".to_owned(), 1)]),
			..AppIds::default()
		};
		StackSource::load(pointer, &bytes, None, ReservedValuesPolicy::default(), app_ids, START)
			.expect("bundled copy is valid")
	};
	let mut took_none = load_paying();
	serve_stored(&mut took_none, &changed, START);
	let mut held = load_paying();
	let launched = held.launch_services().expect("the bundled copy names every service");
	held.hold_host_to(launched).expect("the bundled copy names every service");
	serve_stored(&mut held, &changed, START);

	assert_eq!(
		(
			(took_none.descriptor().sequence, took_none.status().restart_required),
			(held.descriptor().sequence, held.status().restart_required),
		),
		((2, false), (2, true))
	);
}

/// A copy that only moves a chain's endpoints runs at once, so a host that
/// reads its chains from the status follows the move. A native host's own
/// features took their chains at launch and keep them until it restarts, so
/// that host is told to restart, and a host that took none is not. As with a
/// copy that waits for the next start, the host is told only once the record
/// is stored: a restart before that would start from the old copy again.
#[test]
fn a_moved_endpoint_asks_only_a_host_held_to_its_launch_chains_to_restart() {
	let bundled = with_services(published_test_descriptor(1, "first", TEST_STACK_PEOPLE));
	let mut moved = with_services(published_test_descriptor(2, "first", TEST_STACK_PEOPLE));
	test_chain(&mut moved, "People")["rpc"] = serde_json::json!(["wss://moved.test.invalid"]);
	let mut took_none = load(&bundled, None);
	serve_stored(&mut took_none, &moved, START);
	let mut held = load(&bundled, None);
	let launched = held.launch_services().expect("the bundled copy names every service");
	held.hold_host_to(launched).expect("the bundled copy names every service");
	let held_at_start = held.status().restart_required;
	let record = serve(&mut held, &moved, START);
	held.record_not_stored("disk full".to_string());
	let held_before_the_store = (held.descriptor().sequence, held.status().restart_required);
	serve_stored(&mut held, &moved, START + 3600);

	assert_eq!(
		(
			(took_none.descriptor().sequence, took_none.status().restart_required),
			held_at_start,
			record.is_some(),
			held_before_the_store,
			held.status().restart_required,
		),
		((2, false), false, true, (2, false), true)
	);
}

/// Hosts hand over whatever the server answered, so the core alone decides
/// what an answer serves: only a `200` within the cap is a document, a `304`
/// counts only when an `ETag` was sent, and nothing else serves anything.
#[test]
fn only_a_capped_200_or_an_asked_for_304_serves_the_descriptor() {
	let request = |if_none_match: Option<&str>| StackFetchRequest {
		url: "https://stack.example/descriptor.json".to_string(),
		if_none_match: if_none_match.map(str::to_string),
		max_bytes: 4,
	};
	let answer = |status: u16, body: &[u8]| StackFetchAnswer {
		status,
		etag: Some("\"v2\"".to_string()),
		location: None,
		body: body.to_vec(),
	};
	let redirect = StackFetchAnswer {
		location: Some("https://elsewhere.example/".to_string()),
		..answer(302, b"")
	};
	let read =
		|answer: StackFetchAnswer, if_none_match| answer.into_response(&request(if_none_match));

	assert_eq!(
		[
			read(answer(200, b"four"), None),
			read(answer(200, b"five!"), None),
			read(answer(304, b""), Some("\"v1\"")),
			read(answer(304, b""), None),
			read(redirect, None),
			read(answer(204, b""), None),
			read(answer(503, b"busy"), None),
		],
		[
			Ok(StackFetchResponse::Document {
				bytes: b"four".to_vec(),
				etag: Some("\"v2\"".to_string()),
			}),
			Err(StackAnswerError::TooLarge(4)),
			Ok(StackFetchResponse::NotModified),
			Err(StackAnswerError::Status(304)),
			Err(StackAnswerError::Redirect {
				status: 302,
				location: Some("https://elsewhere.example/".to_string()),
			}),
			Err(StackAnswerError::Status(204)),
			Err(StackAnswerError::Status(503)),
		]
	);
}
