use std::sync::Mutex;

use futures::FutureExt;
use trinity_stack::{Pointer, SpecFile};
use truapi::latest::GenericError;

use super::*;
use crate::{
	host_logic::sso::pairing,
	stack::{
		AppIds, POLKADOT_PEOPLE_GENESIS, ReplaceCheck, ReservedValuesPolicy, StackFetchAnswer,
		StackFetchRequest,
	},
	test_support::{
		published_test_descriptor, reserved_test_descriptor, sign_test_descriptor,
		test_build_config, test_descriptor, test_descriptor_chain, test_stack_pointer,
		with_host_services,
	},
	time::ManualTimer,
};

/// A descriptor on `tld` whose People chain lists `people_rpc`.
fn descriptor_with(tld: &str, people_rpc: &str) -> Descriptor {
	let mut descriptor = test_descriptor(tld, [0xa1; 32], [0xbb; 32], [0xcc; 32]);
	let mut people = test_descriptor_chain("People", [0xa1; 32], Some(1004));
	people["rpc"] = serde_json::json!([people_rpc]);
	descriptor["chains"][2] = people;
	serde_json::from_value(descriptor).expect("test descriptor is valid")
}

/// The prompt is the person's only warning before a stack they cannot
/// judge runs, so each fact it states must follow from the one thing that
/// makes it true: no key in the link, any URL the link or descriptor names
/// reached without TLS, or the TLD the build's own stack derives accounts
/// under. A fork's source is another stack's descriptor, so its URL is no risk
/// of this one.
#[test]
fn the_prompt_states_each_risk_the_stack_carries() {
	let signed = test_stack_pointer(Some(&[0x11; 32]));
	let over_http =
		Pointer::new("http://192.168.1.5/stack.json", None).expect("a private address may be http");
	let tls = descriptor_with("testnet", "wss://people.test.invalid");
	let mut http_service = tls.clone();
	http_service.services.push(trinity_stack::Service {
		kind: "ipfs-gateway".to_owned(),
		urls: vec!["HTTP://10.0.0.2/ipfs/".to_owned()],
		chain_id: None,
	});
	let http_spec =
		SpecFile { url: "http://10.0.0.2/relay.json".to_owned(), sha256: "00".repeat(32) };
	let mut http_full_spec = tls.clone();
	http_full_spec.chains[0].full_spec = Some(http_spec.clone());
	let mut http_light_spec = tls.clone();
	http_light_spec.chains[0].light_spec = Some(http_spec);
	let mut http_fork = tls.clone();
	http_fork.fork = Some(trinity_stack::Fork {
		of: trinity_stack::ForkSource { url: "http://10.0.0.2/stack.json".to_owned(), key: None },
		at: 1,
	});
	let prompt = |pointer: &Pointer, descriptor: &Descriptor| {
		let StackImportPrompt { unsigned, local_unencrypted, shares_bundled_tld, .. } =
			StackImportPrompt::new(pointer, descriptor, "paseo");
		(unsigned, local_unencrypted, shares_bundled_tld)
	};

	assert_eq!(
		[
			prompt(&signed, &tls),
			prompt(&test_stack_pointer(None), &tls),
			prompt(&over_http, &tls),
			prompt(&signed, &descriptor_with("testnet", "WS://10.0.0.2:9944")),
			prompt(&signed, &http_service),
			prompt(&signed, &http_full_spec),
			prompt(&signed, &http_light_spec),
			prompt(&signed, &http_fork),
			prompt(&signed, &descriptor_with("paseo", "wss://people.test.invalid")),
		],
		[
			(false, false, false),
			(true, false, false),
			(true, true, false),
			(false, true, false),
			(false, true, false),
			(false, true, false),
			(false, true, false),
			(false, false, false),
			(false, false, true),
		]
	);
}

/// The name is whatever the descriptor's publisher wrote, and the host shows
/// it beside its own words, so line breaks and bidirectional overrides drop
/// out and a long name is cut. A name of zero width spaces reads as empty, so
/// the host can show something in its place.
#[test]
fn the_prompt_shows_the_name_without_what_could_reorder_the_prompt() {
	let named = |name: String| {
		let mut descriptor = descriptor_with("testnet", "wss://people.test.invalid");
		descriptor.name = name;
		StackImportPrompt::new(&test_stack_pointer(None), &descriptor, "paseo").name
	};

	assert_eq!(
		[
			named(" My\nStack\u{2028}\u{202e}kcats ".to_owned()),
			named("n".repeat(200)),
			named("\u{202e} \u{202e}".to_owned()),
			named("\u{200b}\u{feff}".to_owned())
		],
		[
			"MyStackkcats".to_owned(),
			"n".repeat(crate::stack::MAX_DISPLAY_NAME_CHARS),
			String::new(),
			String::new()
		]
	);
}

/// How a store answers.
#[derive(Clone, Copy)]
enum Store {
	Works,
	WriteFails,
	WriteHangs,
	ReadFails,
	ReadHangs,
}

/// A core database holding at most one record, which answers as `store` says.
struct TestRecords {
	record: Mutex<Option<Vec<u8>>>,
	store: Store,
}

impl TestRecords {
	fn new(store: Store) -> Self {
		Self { record: Mutex::new(None), store }
	}

	fn holds_a_record(&self) -> bool {
		self.record.lock().expect("record mutex poisoned").is_some()
	}
}

#[async_trait::async_trait]
impl StackRecords for TestRecords {
	async fn read_stack_record(&self, _stack_id: &str) -> Result<Option<Vec<u8>>, GenericError> {
		match self.store {
			Store::ReadFails => Err("database is corrupt".to_owned().into()),
			Store::ReadHangs => core::future::pending().await,
			_ => Ok(self.record.lock().expect("record mutex poisoned").clone()),
		}
	}

	async fn write_stack_record(
		&self,
		_stack_id: &str,
		record: Vec<u8>,
		check: ReplaceCheck,
	) -> Result<(), GenericError> {
		match self.store {
			Store::WriteFails => Err("disk full".to_owned().into()),
			Store::WriteHangs => core::future::pending().await,
			_ => {
				let mut stored = self.record.lock().expect("record mutex poisoned");
				if stored.as_ref().is_none_or(|stored| check.replaces(stored)) {
					*stored = Some(record);
				}
				Ok(())
			},
		}
	}
}

/// A stack server that serves `body` for every fetch, with an `ETag`.
struct Serving {
	body: Vec<u8>,
}

#[async_trait::async_trait]
impl StackFetcher for Serving {
	async fn fetch_stack_descriptor(
		&self,
		_request: StackFetchRequest,
	) -> Result<StackFetchAnswer, GenericError> {
		Ok(StackFetchAnswer {
			status: 200,
			etag: Some("\"served\"".to_owned()),
			location: None,
			body: self.body.clone(),
		})
	}
}

/// A stack server as a browser sees it when its CORS does not allow
/// `If-None-Match`: the browser fails every request with that header.
struct RefusingIfNoneMatch(Serving);

#[async_trait::async_trait]
impl StackFetcher for RefusingIfNoneMatch {
	async fn fetch_stack_descriptor(
		&self,
		request: StackFetchRequest,
	) -> Result<StackFetchAnswer, GenericError> {
		if request.if_none_match.is_some() {
			return Err("Failed to fetch".to_owned().into());
		}
		self.0.fetch_stack_descriptor(request).await
	}
}

/// A stack server that cannot be reached.
struct Down;

#[async_trait::async_trait]
impl StackFetcher for Down {
	async fn fetch_stack_descriptor(
		&self,
		_request: StackFetchRequest,
	) -> Result<StackFetchAnswer, GenericError> {
		Err("connection refused".to_owned().into())
	}
}

/// The secret of the stack a person imports, another than the bundled one.
const IMPORTED_SECRET: [u8; 32] = [0x77; 32];

/// Longer than the core waits on a store before it gives up.
const STORE_WAIT: core::time::Duration = core::time::Duration::from_secs(30);

/// The pointer of the stack a person imports, and its server serving
/// `descriptor` signed by its publisher.
fn imported_stack(descriptor: &serde_json::Value) -> (Pointer, Serving) {
	let bytes = serde_json::to_vec(descriptor).expect("a JSON value serialises");
	let body = trinity_stack::sign(&bytes, &IMPORTED_SECRET).expect("test descriptor is valid");
	(test_stack_pointer(Some(&IMPORTED_SECRET)), Serving { body })
}

/// The descriptor of a stack an app can launch on, whose People chain has the
/// genesis hash `people`.
fn launchable(people: [u8; 32]) -> serde_json::Value {
	with_host_services(published_test_descriptor(1, "first", people), "https://dub.test.invalid/")
}

/// A build of the signed test stack under `reserved_values` that accepts
/// imports, and its bundled copy.
fn build(reserved_values: serde_json::Value) -> (BuildConfig, Vec<u8>) {
	let (link, bundled) = sign_test_descriptor(&published_test_descriptor(1, "first", [0xa1; 32]));
	let config = test_build_config(&link, reserved_values, &AppIds::default());
	let mut config: serde_json::Value =
		serde_json::from_slice(&config).expect("the test config is JSON");
	config["imports"] = true.into();
	let config = BuildConfig::parse(config.to_string().as_bytes()).expect("the test config reads");
	(config, bundled)
}

/// Imports the stack serving `descriptor` into `records` in a build under
/// `reserved_values`.
fn import_into(
	reserved_values: serde_json::Value,
	descriptor: &serde_json::Value,
	records: &TestRecords,
) -> Result<StackImportPrompt, StackImportError> {
	import_through(&imported_stack(descriptor).1, reserved_values, records)
}

/// Imports the stack `server` serves into `records` in a build under
/// `reserved_values`. Moves the clock on by [`STORE_WAIT`] if the import is
/// still out.
fn import_through(
	server: &dyn StackFetcher,
	reserved_values: serde_json::Value,
	records: &TestRecords,
) -> Result<StackImportPrompt, StackImportError> {
	let (config, bundled) = build(reserved_values);
	let pointer = test_stack_pointer(Some(&IMPORTED_SECRET));
	let timer = ManualTimer::default();
	let mut import = Box::pin(config.import_on(&bundled, pointer, records, server, &timer));
	if let Some(imported) = import.as_mut().now_or_never() {
		return imported;
	}
	timer.advance(STORE_WAIT);
	import.now_or_never().expect("the import ends once the wait is over")
}

/// The person confirms the prompt, and every later start opens the copy the
/// import stored, so an import that did not store one fails with no prompt.
/// A store that cannot be read may hold the copy that pinned the stack, so
/// the import fails there too, and stores no other copy.
#[test]
fn a_host_import_fails_with_no_prompt_when_its_store_does() {
	let descriptor = launchable([0xa1; 32]);
	let import = |store: Store| {
		let records = TestRecords::new(store);
		let imported = import_into(serde_json::json!({ "allowed": false }), &descriptor, &records);
		(imported.map(|prompt| prompt.name), records.holds_a_record())
	};
	let not_stored = |reason: &str| StackImportError::NotStored { reason: reason.to_owned() };
	let unreadable = |reason: &str| StackImportError::StorageUnavailable {
		reason: format!("the stack's stored copy could not be read: {reason}"),
	};

	assert_eq!(
		[
			import(Store::Works),
			import(Store::WriteFails),
			import(Store::WriteHangs),
			import(Store::ReadFails),
			import(Store::ReadHangs),
		],
		[
			(Ok("Test".to_owned()), true),
			(Err(not_stored("disk full")), false),
			(Err(not_stored("not stored within 30s")), false),
			(Err(unreadable("database is corrupt")), false),
			(Err(unreadable("no answer within 5s")), false),
		]
	);
}

/// Opens the imported stack whose stored copy is `descriptor`, in a build under
/// `reserved_values`, and gives whether it is past its `expiresAt`.
fn open_stored(
	reserved_values: serde_json::Value,
	descriptor: &serde_json::Value,
) -> Result<bool, StackError> {
	let (config, _) = build(reserved_values);
	let (pointer, _) = imported_stack(descriptor);
	let opened = config.open_imported(pointer, Box::new(holding(descriptor)));
	futures::executor::block_on(opened).map(|refresh| refresh.status().expired)
}

/// A store that holds the copy a server serving `descriptor` gives.
fn holding(descriptor: &serde_json::Value) -> TestRecords {
	let (pointer, server) = imported_stack(descriptor);
	let (_, record) = futures::executor::block_on(refresh::fetch_first_copy(
		pointer,
		ReservedValuesPolicy::ALLOWED,
		&server,
		&ManualTimer::default(),
		&SystemClock,
	))
	.expect("the server serves the stack");
	TestRecords { record: Mutex::new(Some(record)), store: Store::Works }
}

/// RFC 3: after `expiresAt` a host stops offering the stack. A fetched copy
/// past it is refused and stores no record, and so is one already stored,
/// which the person can still open to finish or switch.
#[test]
fn an_expired_stack_is_not_offered_but_one_already_imported_still_opens() {
	let testnet_build = || serde_json::json!({ "allowed": false });
	let mut expired = launchable([0xa1; 32]);
	expired["expiresAt"] = 1.into();
	let records = TestRecords::new(Store::Works);

	assert_eq!(
		(
			import_into(testnet_build(), &expired, &records),
			records.holds_a_record(),
			import_into(testnet_build(), &expired, &holding(&expired)),
			open_stored(testnet_build(), &expired),
		),
		(Err(StackImportError::Expired), false, Err(StackImportError::Expired), Ok(true))
	);
}

/// Two hosts pair on an imported stack only when each names it by the link it
/// was imported by, so the stack has to keep that link when a later start opens
/// it from the stored copy. A host on another stack refuses the handshake.
#[test]
fn hosts_on_an_imported_stack_pair_by_the_link_it_was_imported_by() {
	let (config, bundled) = build(serde_json::json!({ "allowed": false }));
	let bundled = Stack::bundled(config.pointer(), &bundled, config.reserved_values())
		.expect("the build's own stack opens");
	let (pointer, _) = imported_stack(&launchable([0xa1; 32]));
	let records = holding(&launchable([0xa1; 32]));
	let opened = config.open_imported(pointer.clone(), Box::new(records));
	let imported = futures::executor::block_on(opened).expect("the stored copy opens").stack();
	let deeplink = pairing::build_pairing_deeplink(
		"polkadotapp",
		[0x31; 32],
		[0x42; 32],
		&crate::test_support::pairing_config_on(imported.clone()),
	);
	let refusal_on = |running: &Stack| {
		pairing::decode_pairing_deeplink(&deeplink)
			.expect("a pairing host's own deeplink decodes")
			.require_stack(running)
			.err()
	};

	assert_eq!(imported.pointer(), Some(&pointer));
	assert_eq!(refusal_on(&imported), None);
	std::assert_matches!(
		refusal_on(&bundled),
		Some(pairing::PairingStackRefusal::OtherStack { .. })
	);
}

/// A person picks a stack again after its publisher renewed it, or after it
/// gained a service the app needs. The import would refuse the copy it stored
/// before for good, so it takes the newer one, shows that one in the prompt and
/// stores it for later starts. The stored copy still pins the TLD: a copy on
/// another one is not a renewal, and leaves the stored copy as it was. So does
/// a stored copy that is still good. A newer copy the app cannot launch on is
/// what the import reports, since that is what keeps the stack out now.
#[test]
fn a_stored_copy_that_would_be_refused_is_renewed_from_its_publisher() {
	let testnet_build = || serde_json::json!({ "allowed": false });
	let copy = |name: &str, sequence: u32, generation: &str| {
		let mut descriptor = with_host_services(
			published_test_descriptor(sequence, generation, [0xa1; 32]),
			"https://dub.test.invalid/",
		);
		descriptor["name"] = name.into();
		descriptor
	};
	let stored = copy("Stored", 1, "first");
	let mut expired = stored.clone();
	expired["expiresAt"] = 1.into();
	let mut without_services = stored.clone();
	without_services["services"] = serde_json::json!([]);
	let renewed = copy("Renewed", 2, "first");
	let restarted = copy("Restarted", 2, "second");
	let mut on_another_tld = renewed.clone();
	on_another_tld["tld"] = "other".into();
	let mut renewed_without_services = renewed.clone();
	renewed_without_services["services"] = serde_json::json!([]);
	let import_over = |stored: &serde_json::Value, served: &serde_json::Value| {
		let records = holding(stored);
		let imported = import_into(testnet_build(), served, &records).map(|prompt| prompt.name);
		(imported, name_at_the_next_start(records))
	};

	assert_eq!(
		[
			import_over(&expired, &renewed),
			import_over(&expired, &restarted),
			import_over(&without_services, &restarted),
			import_over(&expired, &on_another_tld),
			import_over(&expired, &renewed_without_services),
			import_over(&stored, &renewed),
		],
		[
			(Ok("Renewed".to_owned()), "Renewed".to_owned()),
			(Ok("Restarted".to_owned()), "Restarted".to_owned()),
			(Ok("Restarted".to_owned()), "Restarted".to_owned()),
			(Err(StackImportError::Expired), "Stored".to_owned()),
			(
				Err(StackImportError::Refused {
					reason: StackError::MissingService {
						service: "dub service together with a turn service",
					}
					.to_string(),
				}),
				"Stored".to_owned(),
			),
			(Ok("Stored".to_owned()), "Stored".to_owned()),
		]
	);
}

/// A browser fails a request with `If-None-Match` when the server's CORS does
/// not allow that header. An import that fails stores nothing, so one that sent
/// the stored copy's `ETag` would fail on every retry while the server has the
/// renewed copy.
#[test]
fn a_stored_copy_is_renewed_from_a_server_that_refuses_a_conditional_fetch() {
	let mut expired = launchable([0xa1; 32]);
	expired["expiresAt"] = 1.into();
	let mut renewed = launchable([0xa1; 32]);
	renewed["sequence"] = 2.into();
	renewed["name"] = "Renewed".into();
	let server = RefusingIfNoneMatch(imported_stack(&renewed).1);
	let testnet_build = serde_json::json!({ "allowed": false });

	assert_eq!(
		import_through(&server, testnet_build, &holding(&expired)).map(|prompt| prompt.name),
		Ok("Renewed".to_owned())
	);
}

/// The descriptor's `name` in the copy a later start opens from `records`.
fn name_at_the_next_start(records: TestRecords) -> String {
	let (config, _) = build(serde_json::json!({ "allowed": false }));
	let pointer = test_stack_pointer(Some(&IMPORTED_SECRET));
	let opened = config.open_imported(pointer, Box::new(records));
	futures::executor::block_on(opened)
		.expect("the stored copy opens")
		.descriptor()
		.name
}

/// A server that is down says nothing about a renewal. The first import of a
/// stack then fails as unreachable. An import over an expired copy still fails
/// as expired, which is what the core knows about the stack, and keeps the copy
/// a later start opens.
#[test]
fn an_import_with_its_server_down_reports_what_the_stored_copy_says() {
	let testnet_build = || serde_json::json!({ "allowed": false });
	let mut expired = launchable([0xa1; 32]);
	expired["expiresAt"] = 1.into();
	let nothing_stored = TestRecords::new(Store::Works);
	let expired_stored = holding(&expired);

	assert_eq!(
		(
			import_through(&Down, testnet_build(), &nothing_stored),
			nothing_stored.holds_a_record(),
			import_through(&Down, testnet_build(), &expired_stored),
			name_at_the_next_start(expired_stored),
		),
		(
			Err(StackImportError::Unreachable {
				reason: StackError::Unreachable { reason: "connection refused".to_owned() }
					.to_string(),
			}),
			false,
			Err(StackImportError::Expired),
			"Test".to_owned(),
		)
	);
}

/// A build that allows its own stack reserved values still never runs an
/// imported stack on them, since it does not know that stack's publisher: a
/// stack naming the `dot` TLD or one of Polkadot's genesis hashes is refused
/// when it is imported and when a stored copy names one.
#[test]
fn a_build_allowed_reserved_values_runs_no_imported_stack_that_names_one() {
	let release_build = || serde_json::json!({ "allowed": true });
	let import = |descriptor: &serde_json::Value| {
		import_into(release_build(), descriptor, &TestRecords::new(Store::Works))
			.map(|prompt| prompt.name)
	};
	let refused = |error: StackError| Err(StackImportError::Refused { reason: error.to_string() });
	let reserved_tld = || StackError::ReservedTld { tld: "dot".to_owned() };
	let on_dot = with_host_services(reserved_test_descriptor(1), "https://dub.test.invalid/");

	assert_eq!(
		(
			import(&on_dot),
			import(&launchable(POLKADOT_PEOPLE_GENESIS)),
			import(&launchable([0xa1; 32])),
			open_stored(release_build(), &on_dot),
		),
		(
			refused(reserved_tld()),
			refused(StackError::ReservedGenesis { genesis_hash: POLKADOT_PEOPLE_GENESIS }),
			Ok("Test".to_owned()),
			Err(reserved_tld()),
		)
	);
}
