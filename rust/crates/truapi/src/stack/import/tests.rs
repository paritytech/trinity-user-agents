use std::sync::atomic::Ordering;

use futures::FutureExt;
use trinity_stack::{Fork, ForkSource, Pointer, Service, SpecFile};
use truapi::latest::GenericError;

use super::*;
use crate::{
	chain_runtime::RuntimeFailure,
	host_logic::sso::pairing::{self, PairingStackRefusal},
	stack::{POLKADOT_PEOPLE_GENESIS, PaymentAssetIds, StackFetchAnswer, StackFetchRequest},
	store::open_memory_core_db,
	test_support::{
		IMPORTED_STACK_SECRET, MemoryStackRecords, TEST_STACK_PEOPLE, expired, pairing_deeplink_on,
		published_test_descriptor, published_test_descriptor_at, reserved_test_descriptor,
		sign_test_descriptor, sign_test_descriptor_with, signed_test_stack,
		stored_test_record_with, test_build_config, test_chain, test_descriptor,
		test_stack_pointer, with_host_services,
	},
	time::ManualTimer,
};

/// A descriptor on `tld` whose People chain lists `people_rpc`.
fn descriptor_with(tld: &str, people_rpc: &str) -> Descriptor {
	let mut descriptor = test_descriptor(tld, TEST_STACK_PEOPLE, [0xbb; 32], [0xcc; 32]);
	test_chain(&mut descriptor, "People")["rpc"] = serde_json::json!([people_rpc]);
	serde_json::from_value(descriptor).expect("test descriptor is valid")
}

/// The prompt is the person's only warning before a stack they cannot judge
/// runs. Each fact it states must therefore follow from the one thing that
/// makes it true: no key in the link, an `http` or `ws` URL in the link, a
/// chain or a service, or the TLD the build's own stack derives accounts under.
/// A fork's source is another stack's descriptor, so its URL is no risk of this
/// one.
#[test]
fn the_prompt_states_each_risk_the_stack_carries() {
	let signed = test_stack_pointer(Some(&[0x11; 32]));
	let over_http =
		Pointer::new("http://192.168.1.5/stack.json", None).expect("a private address may be http");
	let tls = descriptor_with("testnet", "wss://people.test.invalid");
	let mut http_service = tls.clone();
	http_service.services.push(Service {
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
	http_fork.fork = Some(Fork {
		of: ForkSource { url: "http://10.0.0.2/stack.json".to_owned(), key: None },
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
/// out and a long name is cut. A name with nothing visible in it reads as
/// empty, so the host can show something in its place. Invisible characters and
/// spaces around a name cannot pass it off as empty or push it aside. The
/// joiners inside an emoji stay, and so does the selector after one.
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
			named("\u{200b}\u{feff}".to_owned()),
			named("\u{2060}\u{200e} \u{200d}\u{3164}\u{2800}".to_owned()),
			named("\u{202e} Padded \u{202e}".to_owned()),
			named(format!("\u{200d}{}Hidden", " ".repeat(crate::stack::MAX_DISPLAY_NAME_CHARS))),
			named("\u{1f468}\u{200d}\u{1f467} Devs".to_owned()),
			named("Love \u{2764}\u{fe0f}".to_owned())
		],
		[
			"MyStackkcats".to_owned(),
			"n".repeat(crate::stack::MAX_DISPLAY_NAME_CHARS),
			String::new(),
			String::new(),
			String::new(),
			"Padded".to_owned(),
			"Hidden".to_owned(),
			"\u{1f468}\u{200d}\u{1f467} Devs".to_owned(),
			"Love \u{2764}\u{fe0f}".to_owned()
		]
	);
}

/// A host may show why an import failed. The link's author wrote the chain role
/// a refusal names and the address a redirect leads to, and a chain's node wrote
/// the error it answered with. None of them may reorder or take over what the
/// host shows around it.
#[test]
fn a_failed_import_shows_no_text_that_could_reorder_the_message() {
	let written_elsewhere = format!("\u{202e}kcats\n{}", "n".repeat(MAX_REASON_CHARS));
	let shown = |before: &str| {
		let whole = format!("{before}kcats{}", "n".repeat(MAX_REASON_CHARS));
		whole.chars().take(MAX_REASON_CHARS).collect::<String>()
	};
	let bad_role = trinity_stack::Error::ParaId(format!("missing on {written_elsewhere}"));

	assert_eq!(
		[
			StackImportError::from(StackError::Descriptor(bad_role)),
			StackImportError::from(StackError::Unreachable {
				reason: format!("HTTP 302 to {written_elsewhere}"),
			}),
			StackImportError::from(ChainFactsReadError::Chain {
				role: "People".to_owned(),
				failure: RuntimeFailure::host_failure("read", written_elsewhere),
			}),
		],
		[
			StackImportError::Refused {
				reason: shown("stack descriptor refused (para-id): paraId: missing on "),
			},
			StackImportError::Unreachable {
				reason: shown("stack descriptor could not be fetched: HTTP 302 to "),
			},
			StackImportError::Unreachable {
				reason: shown("the People chain cannot be read: read: "),
			},
		]
	);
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

/// The pointer of the stack a person imports.
fn imported_pointer() -> Pointer {
	test_stack_pointer(Some(&IMPORTED_STACK_SECRET))
}

/// The imported stack's server, serving `descriptor` signed by its publisher.
fn serving(descriptor: &serde_json::Value) -> Serving {
	let (_, body) = sign_test_descriptor_with(descriptor, &IMPORTED_STACK_SECRET);
	Serving { body }
}

/// The descriptor of a stack an app can launch on, whose People chain has the
/// genesis hash `people`.
fn launchable(people: [u8; 32]) -> serde_json::Value {
	with_host_services(published_test_descriptor(1, "first", people))
}

/// The reserved values of a build that allows its own stack none.
fn testnet_build() -> serde_json::Value {
	serde_json::json!({ "allowed": false })
}

/// A build of the signed test stack under `reserved_values`, and its bundled
/// copy.
fn build(reserved_values: serde_json::Value) -> (BuildConfig, Vec<u8>) {
	let (link, bundled) = sign_test_descriptor(&published_test_descriptor_at(1));
	let config = test_build_config(&link, reserved_values, &PaymentAssetIds::default());
	(BuildConfig::parse(&config).expect("the test config reads"), bundled)
}

/// Imports the stack serving `descriptor` into `records` in a build under
/// `reserved_values`.
fn import_into(
	reserved_values: serde_json::Value,
	descriptor: &serde_json::Value,
	records: &Arc<MemoryStackRecords>,
) -> Result<StackImportPrompt, StackImportError> {
	import_through(&serving(descriptor), reserved_values, records)
}

/// Imports the stack `server` serves into `records` in a build under
/// `reserved_values`. Moves the clock on by [`refresh::STORE_TIMEOUT`] if the
/// import is still out.
fn import_through(
	server: &dyn StackFetcher,
	reserved_values: serde_json::Value,
	records: &Arc<MemoryStackRecords>,
) -> Result<StackImportPrompt, StackImportError> {
	let (config, bundled) = build(reserved_values);
	let timer = ManualTimer::default();
	let mut import =
		Box::pin(config.import_on(&bundled, imported_pointer(), records, server, &timer));
	if let Some(imported) = import.as_mut().now_or_never() {
		return imported;
	}
	timer.advance(refresh::STORE_TIMEOUT);
	import.now_or_never().expect("the import ends once the wait is over")
}

/// The person confirms the prompt, and every later start opens the copy the
/// import stored, so an import that did not store one fails with no prompt.
/// A store that cannot be read may hold the copy that pinned the stack, so
/// the import fails there too, and stores no other copy.
#[test]
fn a_host_import_fails_with_no_prompt_when_its_store_does() {
	let descriptor = launchable(TEST_STACK_PEOPLE);
	let import = |break_store: fn(&MemoryStackRecords)| {
		let records = Arc::<MemoryStackRecords>::default();
		break_store(&records);
		let imported = import_into(testnet_build(), &descriptor, &records);
		(imported.map(|prompt| prompt.name), holds_a_record(&records))
	};
	let not_stored = |reason: &str| StackImportError::NotStored { reason: reason.to_owned() };
	let unreadable = |reason: &str| StackImportError::StorageUnavailable {
		reason: format!("the stack's stored copy could not be read: {reason}"),
	};

	assert_eq!(
		[
			import(|_works| ()),
			import(|records| records.disk_full.store(true, Ordering::SeqCst)),
			import(|records| records.stuck.store(true, Ordering::SeqCst)),
			import(|records| records.read_fails.store(true, Ordering::SeqCst)),
			import(|records| records.read_stuck.store(true, Ordering::SeqCst)),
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

/// The imported stack as a later start opens it from `records`, in a build
/// under `reserved_values`.
fn open_from(
	records: Arc<MemoryStackRecords>,
	reserved_values: serde_json::Value,
) -> Result<StackRefresh, StackError> {
	let (config, _) = build(reserved_values);
	futures::executor::block_on(config.open_imported(imported_pointer(), Box::new(records)))
}

/// Opens the imported stack whose stored copy is `descriptor`, in a build under
/// `reserved_values`, and gives whether it is past its `expiresAt`.
fn open_stored(
	reserved_values: serde_json::Value,
	descriptor: &serde_json::Value,
) -> Result<bool, StackError> {
	open_from(holding(descriptor), reserved_values).map(|refresh| refresh.status().expired)
}

/// A store that holds a copy of `descriptor`, signed as an imported stack's.
fn holding(descriptor: &serde_json::Value) -> Arc<MemoryStackRecords> {
	let record = stored_test_record_with(descriptor, 0, &IMPORTED_STACK_SECRET);
	MemoryStackRecords::holding(imported_pointer().stack_id(), record)
}

fn holds_a_record(records: &MemoryStackRecords) -> bool {
	!records.records.lock().expect("records mutex poisoned").is_empty()
}

fn not_renewed(renewal: RenewalFailure) -> StackImportError {
	StackImportError::Expired { renewal }
}

/// RFC 3: after `expiresAt` a host stops offering the stack. A fetched copy
/// past it is refused and stores no record, and so is one already stored,
/// which the person can still open to finish or switch.
#[test]
fn an_expired_stack_is_not_offered_but_one_already_imported_still_opens() {
	let expired = expired(launchable(TEST_STACK_PEOPLE));
	let records = Arc::<MemoryStackRecords>::default();

	assert_eq!(
		(
			import_into(testnet_build(), &expired, &records),
			holds_a_record(&records),
			import_into(testnet_build(), &expired, &holding(&expired)),
			open_stored(testnet_build(), &expired),
		),
		(
			Err(not_renewed(RenewalFailure::NoUsableCopy)),
			false,
			Err(not_renewed(RenewalFailure::NoUsableCopy)),
			Ok(true)
		)
	);
}

/// Two hosts pair on an imported stack only when each names it by the link it
/// was imported by, so the stack has to keep that link when a later start opens
/// it from the stored copy. A host on another stack refuses the handshake.
#[test]
fn hosts_on_an_imported_stack_pair_by_the_link_it_was_imported_by() {
	let bundled = signed_test_stack();
	let records = holding(&launchable(TEST_STACK_PEOPLE));
	let imported = open_from(records, testnet_build()).expect("the stored copy opens").stack();
	let deeplink = pairing_deeplink_on(imported.clone());
	let refusal_on = |running: &Stack| {
		pairing::decode_pairing_deeplink(&deeplink)
			.expect("a pairing host's own deeplink decodes")
			.require_stack(running)
			.err()
	};

	assert_eq!(imported.pointer(), Some(&imported_pointer()));
	assert_eq!(refusal_on(&imported), None);
	std::assert_matches!(refusal_on(&bundled), Some(PairingStackRefusal::OtherStack { .. }));
}

/// A person picks a stack again after its publisher renewed it or added a
/// service the app needs. The import would refuse the stored copy, so it takes
/// the newer one, shows it in the prompt and stores it.
///
/// A stored copy that is still good stays. So does one whose publisher moved to
/// another TLD, since the stored copy pins the TLD. The error then says so,
/// because only a new import on empty storage gets the person that copy. A
/// newer copy the core refuses for another reason gives no such advice. When
/// the app cannot launch on the newer copy either, the error is about that copy.
#[test]
fn a_stored_copy_that_would_be_refused_is_renewed_from_its_publisher() {
	let copy = |name: &str, sequence: u32, generation: &str| {
		let mut descriptor =
			with_host_services(published_test_descriptor(sequence, generation, TEST_STACK_PEOPLE));
		descriptor["name"] = name.into();
		descriptor
	};
	let stored = copy("Stored", 1, "first");
	let expired = expired(stored.clone());
	let mut without_services = stored.clone();
	without_services["services"] = serde_json::json!([]);
	let renewed = copy("Renewed", 2, "first");
	let restarted = copy("Restarted", 2, "second");
	let mut on_another_tld = renewed.clone();
	on_another_tld["tld"] = "other".into();
	let mut on_polkadot = launchable(POLKADOT_PEOPLE_GENESIS);
	on_polkadot["sequence"] = 2.into();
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
			import_over(&expired, &on_polkadot),
			import_over(&expired, &renewed_without_services),
			import_over(&stored, &renewed),
		],
		[
			(Ok("Renewed".to_owned()), "Renewed".to_owned()),
			(Ok("Restarted".to_owned()), "Restarted".to_owned()),
			(Ok("Restarted".to_owned()), "Restarted".to_owned()),
			(Err(not_renewed(RenewalFailure::TldChanged)), "Stored".to_owned()),
			(Err(not_renewed(RenewalFailure::NoUsableCopy)), "Stored".to_owned()),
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
/// not allow that header. A failed import stores nothing, so one that sent the
/// stored copy's `ETag` would fail on every retry although the server has the
/// renewed copy.
#[test]
fn a_stored_copy_is_renewed_from_a_server_that_refuses_a_conditional_fetch() {
	let expired = expired(launchable(TEST_STACK_PEOPLE));
	let mut renewed = launchable(TEST_STACK_PEOPLE);
	renewed["sequence"] = 2.into();
	renewed["name"] = "Renewed".into();
	let server = RefusingIfNoneMatch(serving(&renewed));

	assert_eq!(
		import_through(&server, testnet_build(), &holding(&expired)).map(|prompt| prompt.name),
		Ok("Renewed".to_owned())
	);
}

/// The descriptor's `name` in the copy a later start opens from `records`.
fn name_at_the_next_start(records: Arc<MemoryStackRecords>) -> String {
	open_from(records, testnet_build())
		.expect("the stored copy opens")
		.descriptor()
		.name
}

/// A server that is down says nothing about a renewal. A first import then
/// fails as unreachable. An import over an expired copy still fails as expired,
/// which is what the core knows about the stack, and says the server was down,
/// so the person can try again later. It keeps the copy a later start opens.
#[test]
fn an_import_with_its_server_down_reports_what_the_stored_copy_says() {
	let expired = expired(launchable(TEST_STACK_PEOPLE));
	let nothing_stored = Arc::<MemoryStackRecords>::default();
	let expired_stored = holding(&expired);

	assert_eq!(
		(
			import_through(&Down, testnet_build(), &nothing_stored),
			holds_a_record(&nothing_stored),
			import_through(&Down, testnet_build(), &expired_stored),
			name_at_the_next_start(expired_stored),
		),
		(
			Err(StackImportError::Unreachable {
				reason: StackError::Unreachable { reason: "connection refused".to_owned() }
					.to_string(),
			}),
			false,
			Err(not_renewed(RenewalFailure::Unreachable)),
			"Test".to_owned(),
		)
	);
}

/// A build that allows its own stack reserved values does not know an imported
/// stack's publisher, so it never runs that stack on them. A stack naming the
/// `dot` TLD or one of Polkadot's genesis hashes is refused when it is imported
/// and when a stored copy names one.
#[test]
fn a_build_allowed_reserved_values_runs_no_imported_stack_that_names_one() {
	let release_build = || serde_json::json!({ "allowed": true });
	let import = |descriptor: &serde_json::Value| {
		import_into(release_build(), descriptor, &Arc::default()).map(|prompt| prompt.name)
	};
	let refused = |error: StackError| Err(StackImportError::Refused { reason: error.to_string() });
	let reserved_tld = || StackError::ReservedTld { tld: "dot".to_owned() };
	let on_dot = with_host_services(reserved_test_descriptor(1));

	assert_eq!(
		(
			import(&on_dot),
			import(&launchable(POLKADOT_PEOPLE_GENESIS)),
			import(&launchable(TEST_STACK_PEOPLE)),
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

/// An app update can reserve a TLD no stack can have after the person imported
/// a stack. That build's config is at fault, so the start says so.
#[test]
fn a_build_that_reserves_a_tld_no_stack_can_have_opens_no_imported_stack() {
	let build = serde_json::json!({ "allowed": false, "extraTlds": ["li"] });

	assert_eq!(
		open_stored(build, &launchable(TEST_STACK_PEOPLE)),
		Err(StackError::UnsupportedReservedTld { tld: "li".to_owned() })
	);
}

/// A person waits on an import, and a database that is stuck never answers, so
/// the import has to end by itself there too.
#[test]
fn an_import_gives_up_on_a_database_that_does_not_store_the_facts() {
	let db = open_memory_core_db();
	let (release, released) = std::sync::mpsc::channel::<()>();
	let stuck = db.write(move |_| {
		// Fails once the test drops the sender, which ends the write.
		let _ = released.recv();
		Ok(())
	});
	assert!(Box::pin(stuck).as_mut().now_or_never().is_none(), "the write waits for the test");
	let facts = StackChainFacts::parse(br#"{ "stack": "0xkey", "chains": {} }"#)
		.expect("a facts file parses");
	let timer = ManualTimer::default();
	let mut store = Box::pin(store_facts(&facts, &db, &timer));

	assert_eq!(store.as_mut().now_or_never(), None);
	timer.advance(refresh::STORE_TIMEOUT);

	assert_eq!(
		store.now_or_never(),
		Some(Err(StackImportError::NotStored { reason: "not stored within 30s".to_owned() }))
	);
	drop(release);
}
