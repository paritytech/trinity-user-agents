use crate::platform::ChainProvider;

use super::EmbeddedChainProvider;
use crate::config::ChainSource;

#[test]
fn unknown_genesis_is_an_error_naming_the_hash() {
	let provider = EmbeddedChainProvider::builder().build();
	let error = futures::executor::block_on(provider.connect([0xab; 32]))
		.err()
		.expect("connect must fail for an unregistered genesis");
	assert!(error.to_string().contains(&"ab".repeat(32)));
}

/// The genesis hashes of the bundled Paseo Next v2 network.
#[cfg(feature = "networks")]
fn paseo_next_v2() -> crate::NetworkChains {
	let (_, chains) = EmbeddedChainProvider::builder()
		.add_network("paseo-next-v2")
		.expect("the network is bundled");
	chains
}

/// An unregistered chain must not start the light client from the catalog,
/// including on a provider with nothing registered.
#[cfg(all(feature = "ws", feature = "networks"))]
#[test]
fn a_provider_without_the_catalog_does_not_resolve_from_it() {
	let catalog = paseo_next_v2();
	let url = url::Url::parse("ws://people.invalid").expect("static URL parses");
	let empty = EmbeddedChainProvider::builder().build();
	let remote = EmbeddedChainProvider::builder()
		.chain(catalog.people, ChainSource::rpc_node(url))
		.build();

	for provider in [empty, remote] {
		let Err(error) = futures::executor::block_on(provider.connect(catalog.relay)) else {
			panic!("an unregistered genesis must not connect");
		};
		std::assert_matches!(
			error, crate::ProviderError::UnknownGenesis { genesis } if genesis == catalog.relay,
			"{error}"
		);
		assert!(!provider.is_connected(catalog.relay), "the light client never started");
	}
}

/// A chain `connect` would refuse is refused here too, so no stored blob is
/// read for it.
#[cfg(feature = "networks")]
#[test]
fn load_database_refuses_a_chain_the_provider_cannot_connect_to() {
	let catalog = paseo_next_v2();
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	for genesis in [catalog.bulletin, catalog.relay] {
		store.put(genesis, "stored-blob");
	}
	let provider = EmbeddedChainProvider::builder().storage(store.clone()).build();

	let Err(error) = futures::executor::block_on(provider.load_database(catalog.bulletin)) else {
		panic!("a chain the provider cannot connect to has nothing to load");
	};
	std::assert_matches!(
		error, crate::ProviderError::UnknownGenesis { genesis } if genesis == catalog.bulletin,
		"{error}"
	);
	assert_eq!(store.loads.load(std::sync::atomic::Ordering::Relaxed), 0);
}

/// The native bindings register nothing and reach every chain through the
/// catalog, so a catalog chain they never registered still loads.
#[cfg(feature = "networks")]
#[test]
fn load_database_reads_a_catalog_chain_on_a_provider_with_the_catalog() {
	let catalog = paseo_next_v2();
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	store.put(catalog.relay, "stored-blob");
	let provider = EmbeddedChainProvider::builder().catalog().storage(store.clone()).build();

	assert!(
		futures::executor::block_on(provider.load_database(catalog.relay))
			.expect("the store answers")
	);
}

/// The parachain with `parachain_spec`, its relay seeded with a blob.
#[cfg(feature = "smoldot")]
fn parachain_with_a_seeded_relay(parachain_spec: &'static str) -> EmbeddedChainProvider {
	use crate::test_specs::{PARACHAIN_GENESIS, RELAY_GENESIS, RELAY_SPEC};

	EmbeddedChainProvider::builder()
		.chain(RELAY_GENESIS, ChainSource::light_client(RELAY_SPEC).build())
		.parachain(
			PARACHAIN_GENESIS,
			ChainSource::light_client(parachain_spec).build(),
			RELAY_GENESIS,
		)
		.database(RELAY_GENESIS, "relay-blob".to_owned())
		.build()
}

/// A blob registered for a relay goes with the relay source a parachain's
/// connect hands the light client, so a relay that is never connected
/// directly, only brought up behind a parachain, still starts warm.
#[cfg(feature = "smoldot")]
#[test]
fn a_relay_blob_seeds_the_relay_brought_up_behind_a_parachain() {
	use crate::test_specs::{PARACHAIN_GENESIS, PARACHAIN_SPEC, RELAY_GENESIS};

	let provider = parachain_with_a_seeded_relay(PARACHAIN_SPEC);

	let resolved = provider.resolve_seeded(PARACHAIN_GENESIS).expect("the relay is registered");

	let Some((relay, ChainSource::LightClient { database_content, .. })) = resolved.relay else {
		panic!("the parachain syncs through a light-client relay");
	};
	assert_eq!((relay, database_content.as_deref()), (RELAY_GENESIS, Some("relay-blob")));
	assert!(!provider.has_database(RELAY_GENESIS), "the relay took its blob");
}

/// The relay is the chain that warp syncs, so losing its blob to a parachain
/// that failed to start would make the retry sync cold.
#[cfg(feature = "smoldot")]
#[test]
fn a_failed_parachain_connect_keeps_the_relays_blob() {
	use crate::test_specs::{PARACHAIN_GENESIS, RELAY_GENESIS};

	let provider = parachain_with_a_seeded_relay("not a chain spec");

	assert!(futures::executor::block_on(provider.connect(PARACHAIN_GENESIS)).is_err());

	assert!(provider.has_database(RELAY_GENESIS));
}

/// The snapshot round trip resolves against a live light client, and the
/// blob it returns is accepted back as a warm-start seed.
///
/// `chainHead_unstable_finalizedDatabase` first asks the runtime service for
/// the finalized runtime's storage merkle values, and that answer waits on
/// smoldot's sync-mode decision, which no reachable peer will ever settle
/// here. The test platform collapses that deadline; see
/// [`crate::light_platform_test`].
#[cfg(feature = "smoldot")]
#[test]
fn snapshot_round_trips_into_a_seed() {
	const GENESIS: [u8; 32] = [1; 32];
	const SPEC: &str = include_str!("../../tests/fixtures/paseo.json");
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client(SPEC).build())
		.build();
	let blob = futures::executor::block_on(provider.snapshot(GENESIS))
		.expect("the light client answers the finalized-database request");
	assert!(blob.contains("genesisHash"), "unexpected blob: {blob}");

	let seeded = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client(SPEC).build())
		.database(GENESIS, blob)
		.build();
	futures::executor::block_on(seeded.connect(GENESIS))
		.expect("a chain seeded with its own snapshot connects");
}

/// What a blob is stored under.
#[cfg(feature = "smoldot")]
#[derive(PartialEq, Eq, Hash)]
struct StoredKey {
	stack: Option<String>,
	genesis_hash: [u8; 32],
}

/// A store answering from memory, recording what it was asked to keep.
#[cfg(feature = "smoldot")]
#[derive(Default)]
struct MemoryStorageClient {
	stored: std::sync::Mutex<std::collections::HashMap<StoredKey, String>>,
	loads: std::sync::atomic::AtomicUsize,
}

#[cfg(feature = "smoldot")]
impl MemoryStorageClient {
	/// Store `blob` as a provider without a stack would.
	fn put(&self, genesis_hash: [u8; 32], blob: &str) {
		self.stored
			.lock()
			.expect("test store")
			.insert(StoredKey { stack: None, genesis_hash }, blob.to_owned());
	}

	/// The blob a provider without a stack stored.
	fn blob(&self, genesis_hash: [u8; 32]) -> Option<String> {
		let key = StoredKey { stack: None, genesis_hash };
		self.stored.lock().expect("test store").get(&key).cloned()
	}
}

#[cfg(feature = "smoldot")]
#[async_trait::async_trait]
impl crate::storage::StorageClient for MemoryStorageClient {
	async fn load(
		&self,
		genesis_hash: [u8; 32],
		stack: Option<String>,
	) -> Result<Option<String>, crate::storage::StorageClientError> {
		self.loads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
		Ok(self
			.stored
			.lock()
			.expect("test store")
			.get(&StoredKey { stack, genesis_hash })
			.cloned())
	}

	async fn save(
		&self,
		genesis_hash: [u8; 32],
		blob: String,
		stack: Option<String>,
	) -> Result<(), crate::storage::StorageClientError> {
		self.stored
			.lock()
			.expect("test store")
			.insert(StoredKey { stack, genesis_hash }, blob);
		Ok(())
	}
}

#[cfg(feature = "smoldot")]
#[test]
fn saves_the_implicit_relays_database_with_every_host_pipe_open() {
	use crate::test_specs::{PARACHAIN_GENESIS, PARACHAIN_SPEC, RELAY_GENESIS, RELAY_SPEC};
	use futures::executor::block_on;

	let store = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(RELAY_GENESIS, ChainSource::light_client(RELAY_SPEC).build())
		.parachain(
			PARACHAIN_GENESIS,
			ChainSource::light_client(PARACHAIN_SPEC).build(),
			RELAY_GENESIS,
		)
		.storage(store.clone())
		.build();
	let connections: Vec<_> = (0..32)
		.map(|_| block_on(provider.connect(PARACHAIN_GENESIS)).expect("host pipe opens"))
		.collect();
	// A stalled People snapshot must not hold the relay's private pipe.
	let _people_snapshot = block_on(provider.snapshot_pipe(PARACHAIN_GENESIS).lock_owned());
	let save = block_on(async {
		use futures::future::{Either, select};
		let save = std::pin::pin!(provider.save_database(RELAY_GENESIS));
		let deadline = futures_timer::Delay::new(core::time::Duration::from_secs(3));
		match select(save, deadline).await {
			Either::Left((result, _)) => result.expect("relay snapshot succeeds"),
			Either::Right(_) => panic!("People's snapshot blocked the relay"),
		}
	});
	assert!(save);
	let blob = store.blob(RELAY_GENESIS).expect("the relay database was stored");
	assert!(blob.contains("genesisHash"), "snapshot is a finalized database");
	assert!(matches!(
		block_on(provider.connect(PARACHAIN_GENESIS)),
		Err(crate::ProviderError::TooManyConnections { limit: 32 })
	));
	drop(connections);
	assert!(!provider.is_connected(RELAY_GENESIS), "no snapshot pipe holds the relay");
}

/// A stored blob reaches the chain source the light backend is handed.
#[cfg(feature = "smoldot")]
#[test]
#[allow(irrefutable_let_patterns)]
fn a_stored_blob_seeds_a_chain() {
	const GENESIS: [u8; 32] = [3; 32];
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	store.put(GENESIS, "stored-blob");

	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(store.clone())
		.build();

	assert!(
		futures::executor::block_on(provider.load_database(GENESIS)).expect("the store answers"),
		"a stored blob is reported as in hand"
	);

	futures::executor::block_on(provider.load_database(GENESIS)).expect("the store answers");
	assert_eq!(
		store.loads.load(std::sync::atomic::Ordering::Relaxed),
		1,
		"a blob already in hand is not read again"
	);

	let seeded = provider.with_seeded_database(GENESIS, ChainSource::light_client("{}").build());
	let ChainSource::LightClient { database_content, .. } = seeded else {
		panic!("expected a LightClient source");
	};
	assert_eq!(database_content.as_deref(), Some("stored-blob"));
	assert!(
		!provider.has_database(GENESIS),
		"the blob is taken by the chain that consumed it rather than retained"
	);
}

/// An explicitly registered blob is not replaced by the stored one.
#[cfg(feature = "smoldot")]
#[test]
fn an_explicit_blob_wins_over_the_store() {
	const GENESIS: [u8; 32] = [4; 32];
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	store.put(GENESIS, "stored-blob");

	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.database(GENESIS, "explicit-blob".to_owned())
		.storage(store.clone())
		.build();

	assert!(futures::executor::block_on(provider.load_database(GENESIS)).expect("no store read"));
	assert_eq!(
		store.loads.load(std::sync::atomic::Ordering::Relaxed),
		0,
		"an explicit blob means the store is never consulted"
	);
}

/// Persisting a chain nobody connected would start one just to snapshot it.
#[cfg(feature = "smoldot")]
#[test]
fn persist_without_a_connection_stores_nothing() {
	const GENESIS: [u8; 32] = [7; 32];
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(store.clone())
		.build();

	assert!(
		!futures::executor::block_on(provider.save_database(GENESIS))
			.expect("no snapshot attempted"),
		"a chain that was never connected has nothing to store"
	);
	assert!(
		store.stored.lock().expect("test store").is_empty(),
		"nothing is written for a chain that was never connected"
	);
}

/// A client implemented in Rust is driven by both database calls, which is
/// the coverage the deleted file store used to give.
#[cfg(feature = "smoldot")]
#[test]
// Without the `ws` backend the enum has a single variant, making the
// let-else below irrefutable there.
#[allow(irrefutable_let_patterns)]
fn a_rust_client_is_driven_by_both_database_calls() {
	const GENESIS: [u8; 32] = [10; 32];
	let client = std::sync::Arc::new(MemoryStorageClient::default());
	client.put(GENESIS, "stored-blob");

	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	assert!(
		futures::executor::block_on(provider.load_database(GENESIS)).expect("the client answers")
	);
	assert_eq!(client.loads.load(std::sync::atomic::Ordering::Relaxed), 1);

	let seeded = provider.with_seeded_database(GENESIS, ChainSource::light_client("{}").build());
	let ChainSource::LightClient { database_content, .. } = seeded else {
		panic!("expected a LightClient source");
	};
	assert_eq!(
		database_content.as_deref(),
		Some("stored-blob"),
		"what the client returned is what the chain is seeded with"
	);
}

/// A snapshot that lost the runtime code must not replace a stored blob
/// that still has it. Flipping the guard in `store_blob` makes this fail,
/// which the unit test on `is_worth_storing` alone does not catch.
#[cfg(feature = "smoldot")]
#[test]
fn a_snapshot_without_the_runtime_code_does_not_replace_one_with_it() {
	const GENESIS: [u8; 32] = [11; 32];
	const WITH_CODE: &str = r#"{"chain":{"a":1},"runtimeCode":"AAAA"}"#;
	const WITHOUT_CODE: &str = r#"{"chain":{"a":1}}"#;

	let client = std::sync::Arc::new(MemoryStorageClient::default());
	client.put(GENESIS, WITH_CODE);

	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	assert!(
		!futures::executor::block_on(provider.store_blob(GENESIS, WITHOUT_CODE.to_owned()))
			.expect("the client answers"),
		"a blob that lost the runtime code is not worth storing"
	);
	assert_eq!(client.blob(GENESIS), Some(WITH_CODE.to_owned()), "the better blob is still there");
}

/// A blob carrying the runtime code always wins, and does so without
/// reading the stored one back.
#[cfg(feature = "smoldot")]
#[test]
fn a_snapshot_with_the_runtime_code_is_stored_without_a_read() {
	const GENESIS: [u8; 32] = [12; 32];
	const WITH_CODE: &str = r#"{"chain":{"a":1},"runtimeCode":"AAAA"}"#;

	let client = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	assert!(
		futures::executor::block_on(provider.store_blob(GENESIS, WITH_CODE.to_owned()))
			.expect("the client accepts it")
	);
	assert_eq!(
		client.loads.load(std::sync::atomic::Ordering::Relaxed),
		0,
		"a blob with the runtime code needs no comparison"
	);
	assert_eq!(client.blob(GENESIS), Some(WITH_CODE.to_owned()));
}

/// A blob with nothing finalized is never stored, whatever is there.
#[cfg(feature = "smoldot")]
#[test]
fn a_snapshot_with_no_chain_information_is_never_stored() {
	const GENESIS: [u8; 32] = [13; 32];

	let client = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	assert!(
		!futures::executor::block_on(
			provider.store_blob(GENESIS, r#"{"genesisHash":"0x01"}"#.to_owned())
		)
		.expect("the client answers")
	);
	assert!(client.stored.lock().expect("test client").is_empty());
}

/// Once this provider has written, it knows what it left behind and stops
/// reading the blob back on every snapshot.
#[cfg(feature = "smoldot")]
#[test]
fn the_stored_quality_is_remembered_after_the_first_write() {
	const GENESIS: [u8; 32] = [14; 32];
	const WITHOUT_CODE: &str = r#"{"chain":{"a":1}}"#;

	let client = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	for _ in 0..3 {
		assert!(
			futures::executor::block_on(provider.store_blob(GENESIS, WITHOUT_CODE.to_owned()))
				.expect("the client answers")
		);
	}
	assert_eq!(
		client.loads.load(std::sync::atomic::Ordering::Relaxed),
		1,
		"only the first write has to look at what was already there"
	);
}

/// A provider with nowhere to keep blobs says so, rather than answering the
/// same way a working client answers for a chain it has nothing stored for.
#[cfg(feature = "smoldot")]
#[test]
fn load_database_without_storage_is_an_error_naming_what_is_missing() {
	let provider = EmbeddedChainProvider::builder()
		.chain([5; 32], ChainSource::light_client("{}").build())
		.build();
	let error = futures::executor::block_on(provider.load_database([5; 32]))
		.expect_err("a provider with no storage cannot load a database");
	assert!(error.to_string().contains("without storage"), "{error}");
}

#[cfg(feature = "ws")]
#[test]
// On wasm32 without the smoldot backend the enum has a single variant,
// making the let-else irrefutable there.
#[allow(irrefutable_let_patterns)]
fn later_registration_wins() {
	let first = url::Url::parse("ws://first.example").expect("static URL parses");
	let second = url::Url::parse("ws://second.example").expect("static URL parses");
	let provider = EmbeddedChainProvider::builder()
		.chain([1; 32], ChainSource::rpc_node(first))
		.chain([1; 32], ChainSource::rpc_node(second.clone()))
		.build();
	let ChainSource::RpcNode { url } = &provider.chains[&[1; 32]] else {
		panic!("expected an RpcNode source");
	};
	assert_eq!(*url, second);
}

/// A provider built for the test stack with `stack`'s specs.
#[cfg(feature = "smoldot")]
fn stack_provider(
	stack: crate::LightStack,
	store: &std::sync::Arc<MemoryStorageClient>,
) -> EmbeddedChainProvider {
	EmbeddedChainProvider::builder().stack(stack).storage(store.clone()).build()
}

/// A spec that could not be fetched leaves its chain unknown and the rest of
/// the stack running, and the chain comes up on the same provider once the
/// host has the spec.
#[cfg(feature = "smoldot")]
#[test]
fn a_chain_without_its_spec_is_unknown_until_the_spec_is_added() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_ID, genesis, stack};

	let (relay, people) = (genesis(RELAY_SPEC), genesis(PEOPLE_SPEC));
	let stack = stack(STACK_ID, "one");
	stack.add_light_spec(people, PEOPLE_SPEC.as_bytes()).expect("the spec matches");
	let provider = EmbeddedChainProvider::builder().stack(stack).build();

	let refusals =
		[relay, people].map(|genesis| futures::executor::block_on(provider.connect(genesis)).err());
	assert_eq!(
		refusals,
		[
			Some(crate::ProviderError::UnknownGenesis { genesis: relay }),
			Some(crate::ProviderError::UnknownRelay { relay }),
		]
	);

	provider.add_light_spec(relay, RELAY_SPEC.as_bytes()).expect("the spec matches");
	let _connection = futures::executor::block_on(provider.connect(people))
		.expect("People syncs through the relay the descriptor names");
	assert_eq!(provider.relay_count(), 1, "the relay came up behind People");
	assert_eq!(provider.relay_of(people), Some(relay));
}

/// A spec arriving after the build is checked like one arriving before it.
#[cfg(feature = "smoldot")]
#[test]
fn a_wrong_spec_added_after_the_build_is_refused() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_ID, genesis, stack};

	let relay = genesis(RELAY_SPEC);
	let provider = EmbeddedChainProvider::builder().stack(stack(STACK_ID, "one")).build();

	let error = provider
		.add_light_spec(relay, PEOPLE_SPEC.as_bytes())
		.expect_err("People's spec is not the relay's");

	assert_eq!(
		error,
		crate::ProviderError::LightSpec {
			role: "Relay".to_owned(),
			genesis: relay,
			source: trinity_stack::Error::SpecDigest,
		}
	);
	assert_eq!(
		EmbeddedChainProvider::builder()
			.build()
			.add_light_spec(relay, RELAY_SPEC.as_bytes()),
		Err(crate::ProviderError::NoStack),
		"a provider without a stack has no descriptor to check a spec against"
	);
}

/// A stack's provider answers only for its descriptor's chains, so a host
/// that asked for one stack never syncs a bundled network instead.
#[cfg(feature = "networks")]
#[test]
fn a_stack_provider_does_not_resolve_from_the_catalog() {
	use crate::test_stack::{STACK_ID, synced_stack};

	let catalog = paseo_next_v2();
	let provider = EmbeddedChainProvider::builder()
		.catalog()
		.stack(synced_stack(STACK_ID, "one"))
		.build();

	let Err(error) = futures::executor::block_on(provider.connect(catalog.people)) else {
		panic!("a chain outside the stack must not connect");
	};
	assert_eq!(error, crate::ProviderError::UnknownGenesis { genesis: catalog.people });
	assert!(provider.relay_of(catalog.people).is_none());
}

/// A fork shares its source's genesis hashes, so the genesis hash alone would
/// hand one stack the other's finalized state. A wipe keeps the stack and
/// changes its generation, and the old chains' state must not seed the new.
#[cfg(feature = "smoldot")]
#[test]
fn a_database_is_read_only_by_its_own_stack_and_generation() {
	use crate::test_stack::{PEOPLE_SPEC, STACK_ID, genesis, synced_stack};

	const FORK_ID: &str = "https://fork.example/descriptor.json";
	const WITH_CODE: &str = r#"{"chain":{"a":1},"runtimeCode":"AAAA"}"#;
	const WITHOUT_CODE: &str = r#"{"chain":{"b":2}}"#;
	let people = genesis(PEOPLE_SPEC);
	let store = std::sync::Arc::new(MemoryStorageClient::default());
	use futures::executor::block_on;

	let writer = stack_provider(synced_stack(STACK_ID, "one"), &store);
	assert!(block_on(writer.store_blob(people, WITH_CODE.to_owned())).expect("the store answers"));

	let loads = [(STACK_ID, "one"), (STACK_ID, "two"), (FORK_ID, "one")].map(|(id, generation)| {
		let reader = stack_provider(synced_stack(id, generation), &store);
		block_on(reader.load_database(people)).expect("the store answers")
	});
	assert_eq!(loads, [true, false, false]);
	assert!(store.blob(people).is_none(), "nothing is kept outside a stack");

	// A store that ignores the stack answers the fork with the source's blob.
	// The blob names its stack, so the fork still reads nothing.
	let key = |stack: &str| StoredKey { stack: Some(stack.to_owned()), genesis_hash: people };
	let of_source = store.stored.lock().expect("test store")[&key(STACK_ID)].clone();
	store.stored.lock().expect("test store").insert(key(FORK_ID), of_source);
	let fork = stack_provider(synced_stack(FORK_ID, "one"), &store);
	assert!(!block_on(fork.load_database(people)).expect("the store answers"));

	// The earlier generation's blob has the runtime code, which would keep a
	// weaker blob of the same generation out. It is not this generation's, so
	// the new one replaces it.
	let next = stack_provider(synced_stack(STACK_ID, "two"), &store);
	assert!(block_on(next.store_blob(people, WITHOUT_CODE.to_owned())).expect("the store answers"));
	assert_eq!(
		store.stored.lock().expect("test store").get(&key(STACK_ID)),
		Some(&crate::storage::Header { stack: STACK_ID, generation: "two" }.seal(WITHOUT_CODE))
	);
}

/// A host waits on the relay `relay_of` names, so it must be the one a connect
/// brings up: none for a chain registered as a remote node, whatever the stack
/// says of it.
#[cfg(all(feature = "ws", feature = "smoldot"))]
#[test]
fn a_registered_chain_has_only_the_relay_it_was_registered_with() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_ID, genesis, synced_stack};

	let (relay, people) = (genesis(RELAY_SPEC), genesis(PEOPLE_SPEC));
	let url = url::Url::parse("ws://people.invalid").expect("static URL parses");

	let from_stack = EmbeddedChainProvider::builder().stack(synced_stack(STACK_ID, "one")).build();
	let registered = EmbeddedChainProvider::builder()
		.chain(people, ChainSource::rpc_node(url))
		.stack(synced_stack(STACK_ID, "one"))
		.build();

	assert_eq!([from_stack.relay_of(people), registered.relay_of(people)], [Some(relay), None]);
}

/// A store that ignores the stack answers a provider without one with what a
/// stack's provider stored. The light client would discard it, so it must not
/// count as stored state either, or its runtime code would keep this
/// provider's own snapshot out.
#[cfg(feature = "smoldot")]
#[test]
fn a_provider_without_a_stack_does_not_read_a_stacks_blob() {
	use futures::executor::block_on;

	const GENESIS: [u8; 32] = [11; 32];
	const WITH_CODE: &str = r#"{"chain":{"a":1},"runtimeCode":"AAAA"}"#;
	const WITHOUT_CODE: &str = r#"{"chain":{"a":1}}"#;
	let of_a_stack = crate::storage::Header { stack: "stack", generation: "one" }.seal(WITH_CODE);
	let client = std::sync::Arc::new(MemoryStorageClient::default());
	client.put(GENESIS, &of_a_stack);
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	let loaded = block_on(provider.load_database(GENESIS)).expect("the client answers");
	let replaced = block_on(provider.store_blob(GENESIS, WITHOUT_CODE.to_owned()))
		.expect("the client answers");

	assert_eq!(
		(loaded, replaced, client.blob(GENESIS)),
		(false, true, Some(WITHOUT_CODE.to_owned()))
	);
}

/// A provider being replaced must not land a snapshot over what its successor
/// stored under the same stack and genesis hash: once it has stopped saving,
/// a blob that reaches the store step is not written.
#[cfg(feature = "smoldot")]
#[test]
fn a_provider_that_stopped_saving_stores_nothing() {
	use futures::executor::block_on;

	const GENESIS: [u8; 32] = [12; 32];
	const WITH_CODE: &str = r#"{"chain":{"a":1},"runtimeCode":"AAAA"}"#;
	let client = std::sync::Arc::new(MemoryStorageClient::default());
	let provider = EmbeddedChainProvider::builder()
		.chain(GENESIS, ChainSource::light_client("{}").build())
		.storage(client.clone())
		.build();

	provider.stop_saving();

	assert_eq!(block_on(provider.store_blob(GENESIS, WITH_CODE.to_owned())), Ok(false));
	assert_eq!(client.blob(GENESIS), None);
}

/// A registered chain wins as a relay too: a stack's parachain comes up
/// behind a relay registered on the provider, and a registered parachain
/// behind the stack's relay.
#[cfg(feature = "smoldot")]
#[test]
fn a_relay_registered_or_from_the_stack_serves_a_parachain_from_the_other() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_ID, genesis, stack};

	let (relay, people) = (genesis(RELAY_SPEC), genesis(PEOPLE_SPEC));
	let people_from_stack = stack(STACK_ID, "one");
	people_from_stack
		.add_light_spec(people, PEOPLE_SPEC.as_bytes())
		.expect("the spec matches");
	let relay_from_stack = stack(STACK_ID, "one");
	relay_from_stack
		.add_light_spec(relay, RELAY_SPEC.as_bytes())
		.expect("the spec matches");
	let providers = [
		EmbeddedChainProvider::builder()
			.chain(relay, ChainSource::light_client(RELAY_SPEC).build())
			.stack(people_from_stack)
			.build(),
		EmbeddedChainProvider::builder()
			.parachain(people, ChainSource::light_client(PEOPLE_SPEC).build(), relay)
			.stack(relay_from_stack)
			.build(),
	];

	for provider in providers {
		let _connection = futures::executor::block_on(provider.connect(people))
			.expect("People syncs through the relay");
		assert_eq!(provider.relay_count(), 1, "the relay came up behind People");
	}
}

/// A parachain is unknown until its relay's spec is added, so no stored blob
/// is read for a chain `connect` would refuse.
#[cfg(feature = "smoldot")]
#[test]
fn load_database_refuses_a_stack_parachain_without_its_relays_spec() {
	use crate::test_stack::{PEOPLE_SPEC, RELAY_SPEC, STACK_ID, genesis, stack};

	let (relay, people) = (genesis(RELAY_SPEC), genesis(PEOPLE_SPEC));
	let stack = stack(STACK_ID, "one");
	stack.add_light_spec(people, PEOPLE_SPEC.as_bytes()).expect("the spec matches");
	let provider = EmbeddedChainProvider::builder().stack(stack).build();

	assert_eq!(
		futures::executor::block_on(provider.load_database(people)),
		Err(crate::ProviderError::UnknownRelay { relay })
	);
}

/// A stack's provider never resolves from the catalog, so it has nothing to
/// load for a catalog chain either, even when built with `catalog()`.
#[cfg(feature = "networks")]
#[test]
fn load_database_refuses_a_catalog_chain_on_a_stack_provider() {
	use crate::test_stack::{STACK_ID, synced_stack};

	let catalog = paseo_next_v2();
	let provider = EmbeddedChainProvider::builder()
		.catalog()
		.stack(synced_stack(STACK_ID, "one"))
		.build();

	assert_eq!(
		futures::executor::block_on(provider.load_database(catalog.people)),
		Err(crate::ProviderError::UnknownGenesis { genesis: catalog.people })
	);
}

/// Only a chain the catalog answered for is logged under a bundled network:
/// a stack chain with a bundled genesis hash, as a fork's has, is not.
#[cfg(feature = "networks")]
#[test]
fn only_a_chain_resolved_from_the_catalog_names_its_bundled_network() {
	use crate::test_stack::{ASSET_HUB_SPEC, STACK_ID, genesis, synced_stack};

	let asset_hub = genesis(ASSET_HUB_SPEC);
	let stack = synced_stack(STACK_ID, "one");
	stack
		.add_light_spec(asset_hub, ASSET_HUB_SPEC.as_bytes())
		.expect("the spec matches");
	let providers = [
		EmbeddedChainProvider::builder().catalog().stack(stack).build(),
		EmbeddedChainProvider::builder().catalog().build(),
	];

	assert_eq!(
		providers.map(|provider| provider.resolve(asset_hub).expect("resolves").catalog_service),
		[None, Some(("paseo-next-v2", "asset-hub"))]
	);
}
