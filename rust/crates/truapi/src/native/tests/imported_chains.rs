//! What a host knows of an imported stack's chains before it first runs it.
//!
//! The import dials the stack's own RPC nodes, so these serve them on this
//! machine.

use std::{net::TcpListener, sync::LazyLock};

use futures::future::Either;
use serde_json::Value;
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use trinity_stack::{Chain, Descriptor};

use super::{config::ParsedStack, *};
use crate::{
	chain::Node,
	chain_runtime::encode_hex,
	native::platform::StackFetcherHost,
	stack::{ChainFacts, HeldAsset},
	test_support::{PEOPLE_METADATA, local_node, test_chain, test_chains, test_descriptor_chain},
};

/// The asset the importable stack's Asset Hub issues.
pub const ISSUED_ASSET: u32 = 1984;

/// The URL each chain of the importable stack is served at, by role, for as
/// long as the test process runs.
static NODE_URLS: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
	let descriptor: Descriptor =
		serde_json::from_value(unserved_descriptor("testnet")).expect("a descriptor");
	descriptor
		.chains
		.into_iter()
		.map(|chain| {
			let (listener, url) = local_node();
			let role = chain.role.clone();
			std::thread::spawn(move || serve_node(listener, chain));
			(role, url)
		})
		.collect()
});

/// `descriptor` with every chain served by the nodes of this module.
pub fn served(descriptor: Value) -> Value {
	NODE_URLS
		.iter()
		.fold(descriptor, |descriptor, (role, url)| with_nodes(descriptor, role, vec![url.clone()]))
}

/// Answers each connection to `listener` as a fresh node of `chain`.
fn serve_node(listener: TcpListener, chain: Chain) {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("a runtime for the node");
	listener.set_nonblocking(true).expect("the listener turns nonblocking");
	runtime.block_on(async {
		let listener =
			tokio::net::TcpListener::from_std(listener).expect("tokio takes the listener");
		while let Ok((stream, _)) = listener.accept().await {
			tokio::spawn(answer(stream, node(&chain)));
		}
	});
}

/// The node of `chain`.
fn node(chain: &Chain) -> Node {
	let mut node = Node::new(3, 5);
	node.genesis_hash = chain.genesis();
	node.spec_properties = serde_json::json!({ "tokenSymbol": "TST", "tokenDecimals": 10 });
	match chain.role.as_str() {
		"AssetHub" => stack::issue_pusd(&mut node, ISSUED_ASSET),
		"People" => node.metadata = PEOPLE_METADATA,
		_ => {},
	}
	node
}

/// Answers the JSON-RPC requests on `stream` from `node`.
async fn answer(stream: TcpStream, mut node: Node) {
	use futures::SinkExt;

	let mut socket = tokio_tungstenite::accept_async(stream).await.expect("a WebSocket handshake");
	while let Some(Ok(message)) = socket.next().await {
		let Message::Text(request) = message else { continue };
		for frame in node.respond(&request) {
			if socket.send(Message::Text(frame)).await.is_err() {
				return;
			}
		}
	}
}

/// What the app gets of the stack imported into `directory`, by role, when no
/// core ever ran it.
fn facts_before_the_first_start(directory: &Path) -> BTreeMap<String, ChainFacts> {
	let directory = directory.to_string_lossy().into_owned();
	let services = importing_stack(true, Some(unsigned_link()))
		.launch_services(Some(directory.clone()))
		.expect("the imported stack gives launch services");
	let mut facts = services.chain_facts(Some(directory), None).expect("the database reads");
	services
		.chains
		.iter()
		.filter_map(|chain| Some((chain.role.clone(), facts.remove(&chain.chain_id)?)))
		.collect()
}

/// An app builds its wallet, chats and payments once, at launch, from what the
/// core says of the chains. No build ships a facts file for a stack a person
/// scanned, so everything has to be there before the core has ever run it.
#[test]
fn an_imported_stack_is_described_before_its_first_start() {
	let directory = tempfile::tempdir().expect("a temporary directory");

	import_paying(&directory, importable_descriptor("testnet")).expect("the stack imports");

	let chain = |address_prefix| ChainFacts {
		native_token: Some(stack::token("TST", 10)),
		address_prefix: Some(address_prefix),
		payment_asset: None,
	};
	let paid_in =
		HeldAsset { asset_id: 65, key: "0x010300a10f043205011f".to_owned(), ..stack::held_pusd() };
	assert_eq!(
		facts_before_the_first_start(directory.path()),
		BTreeMap::from([
			("AssetHub".to_owned(), chain(0)),
			("Bulletin".to_owned(), chain(0)),
			("People".to_owned(), ChainFacts { payment_asset: Some(paid_in), ..chain(42) }),
		])
	);
}

/// Imports the stack serving `descriptor` into `directory`.
fn import_paying(directory: &TempDir, descriptor: Value) -> Result<StackImport, StackImportError> {
	import(importing_stack(true, Some(unsigned_link())), directory.path(), descriptor)
}

/// Why the app cannot start the stack imported into `directory`, `None` when it
/// can.
fn start_failure(directory: &TempDir) -> Option<NativeRuntimeConfigError> {
	importing_stack(true, Some(unsigned_link()))
		.launch_services(Some(directory.path().to_string_lossy().into_owned()))
		.err()
}

/// Asset Hub's token as the app gets it for the stack in `directory`.
fn asset_hub_symbol(directory: &TempDir) -> Option<String> {
	let facts = facts_before_the_first_start(directory.path());
	Some(facts.get("AssetHub")?.native_token.as_ref()?.symbol().to_owned())
}

/// A URL of this machine that refuses every connection.
fn refusing_url() -> String {
	local_node().1
}

/// Sets the nodes of the chain in `role` to `rpc`.
fn with_nodes(mut descriptor: Value, role: &str, rpc: Vec<String>) -> Value {
	test_chain(&mut descriptor, role)["rpc"] = rpc.into();
	descriptor
}

/// An app that started without the payment asset would have no wallet until it
/// is restarted, and nothing would tell the person why. So the import says which
/// chain it could not read and stores nothing, and trying again later works. An
/// asset that is not on its chain is the stack's fault, and so is a chain with
/// another genesis hash. Trying again does not fix either.
#[test]
fn a_stack_whose_chains_cannot_be_read_is_not_imported() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let people_down = with_nodes(importable_descriptor("testnet"), "People", vec![refusing_url()]);
	let mut paying_in_nothing = importable_descriptor("testnet");
	paying_in_nothing["assets"][0]["id"] = (ISSUED_ASSET + 1).into();
	let mut with_old_people = importable_descriptor("testnet");
	test_chain(&mut with_old_people, "People")["genesisHash"] = encode_hex(&[0x77; 32]).into();

	std::assert_matches!(
		import_paying(&directory, people_down),
		Err(StackImportError::Unreachable { reason })
			if reason.starts_with("the People chain cannot be read: ")
	);
	assert_eq!(
		(
			import_paying(&directory, paying_in_nothing),
			import_paying(&directory, with_old_people),
			start_failure(&directory),
			import_paying(&directory, importable_descriptor("testnet")).map(|_| ()),
			start_failure(&directory),
		),
		(
			Err(StackImportError::Refused {
				reason:
					"the payment asset cannot be read: Assets holds no asset 1985 with a symbol"
						.to_owned(),
			}),
			Err(StackImportError::Refused {
				reason: format!(
					"the People chain gave genesis hash {}, not {}",
					encode_hex(&[0xa3; 32]),
					encode_hex(&[0x77; 32]),
				),
			}),
			Some(NativeRuntimeConfigError::NotImported),
			Ok(()),
			None,
		)
	);
}

/// A public node is often down while the chain's others work. Which node of a
/// list is down differs by chain, so each chain has to find its own.
#[test]
fn an_import_moves_on_from_nodes_that_are_down() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let node = |role: &str| NODE_URLS[role].clone();
	let with_down = |working: String| -> Vec<String> {
		std::iter::repeat_with(refusing_url).take(7).chain([working]).collect()
	};
	let bulletin = with_down(node("Bulletin"));
	let people = with_down(node("People"));
	let descriptor = with_nodes(
		with_nodes(importable_descriptor("testnet"), "Bulletin", bulletin),
		"People",
		people,
	);

	import_paying(&directory, descriptor).expect("each chain has a node that works");
}

/// A stack can list chains that only serve tools, often on one node. The app
/// runs without them and without the relay, so none of them can stop an import.
/// A chain that issues or holds the payment asset can, whatever its role.
#[test]
fn only_a_chain_the_app_needs_can_stop_an_import() {
	let mut descriptor = importable_descriptor("testnet");
	let tools = test_descriptor_chain("Web3Storage", [0x3b; 32], Some(3000));
	test_chains(&mut descriptor).push(tools);
	let descriptor = ["Relay", "Web3Storage"]
		.into_iter()
		.fold(descriptor, |descriptor, role| with_nodes(descriptor, role, vec![refusing_url()]));
	let mut issued_on_tools = descriptor.clone();
	issued_on_tools["assets"][0]["chain"] = "Web3Storage".into();
	let mut held_on_tools = descriptor.clone();
	held_on_tools["coinage"]["chain"] = "Web3Storage".into();
	let import_afresh = |descriptor| {
		let directory = tempfile::tempdir().expect("a temporary directory");
		import_paying(&directory, descriptor).map(|_| ())
	};

	assert_eq!(import_afresh(descriptor), Ok(()));
	for paying_over_tools in [issued_on_tools, held_on_tools] {
		std::assert_matches!(
			import_afresh(paying_over_tools),
			Err(StackImportError::Unreachable { reason })
				if reason.starts_with("the Web3Storage chain cannot be read: ")
		);
	}
}

/// A stack the app can start has its facts, so when the disk takes only one of
/// the two, the import fails and the app cannot start the stack. Once the disk
/// works again, importing again gives both.
#[test]
fn an_import_that_cannot_store_everything_leaves_no_stack_to_start() {
	let refused = |table: &str| StackImportError::NotStored { reason: format!("{table} is full") };
	let import_with_full = |fill: &str| {
		let directory = tempfile::tempdir().expect("a temporary directory");
		alter_core_db(directory.path(), fill);
		let failed = import_paying(&directory, importable_descriptor("testnet")).err();
		let start = start_failure(&directory);
		alter_core_db(directory.path(), "DROP TRIGGER full");
		import_paying(&directory, importable_descriptor("testnet")).expect("the disk works again");
		(failed, start, asset_hub_symbol(&directory))
	};

	let facts_full = import_with_full(
		r#"
			CREATE TRIGGER full
			BEFORE INSERT ON imported_chain_facts
			BEGIN SELECT RAISE(ABORT, 'imported_chain_facts is full'); END
		"#,
	);
	let records_full = import_with_full(
		r#"
			CREATE TRIGGER full
			BEFORE INSERT ON stack_record
			BEGIN SELECT RAISE(ABORT, 'stack_record is full'); END
		"#,
	);

	let not_imported = || Some(NativeRuntimeConfigError::NotImported);
	let stored = || Some("TST".to_owned());
	assert_eq!(
		[facts_full, records_full],
		[
			(Some(refused("imported_chain_facts")), not_imported(), stored()),
			(Some(refused("stack_record")), not_imported(), stored()),
		]
	);
}

/// The app can be closed, or the person can go back, while a chain keeps the
/// import waiting. That must not leave a stack that starts without its facts,
/// and the next import works.
#[test]
fn an_interrupted_import_leaves_no_stack_to_start() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let (silent, silent_url) = local_node();
	let waiting = with_nodes(importable_descriptor("testnet"), "People", vec![silent_url]);
	let fetcher =
		Arc::new(ImportHost { served: serde_json::to_vec(&waiting).expect("a JSON value") });
	let stack = importing_stack(true, Some(unsigned_link()));
	let import = stack.import_stack(directory.path().to_string_lossy().into_owned(), fetcher);
	let (told, connected) = futures::channel::oneshot::channel();
	std::thread::spawn(move || told.send(silent.accept()));

	let given_up = matches!(
		futures::executor::block_on(futures::future::select(Box::pin(import), connected)),
		Either::Right(_)
	);

	assert!(given_up, "the import waits for the People chain until the person gives up");
	assert_eq!(start_failure(&directory), Some(NativeRuntimeConfigError::NotImported));
	import_paying(&directory, importable_descriptor("testnet")).expect("the next import works");
	assert_eq!(asset_hub_symbol(&directory), Some("TST".to_owned()));
}

/// A person can scan a stack's link again, also with its chains down, so an
/// import that has the stack and its facts reads nothing. It reads the chains
/// again when it fetched the descriptor, which can change them, and when the
/// facts are missing, do not read, or lack the payment asset or a chain, as
/// after a refresh that changed one.
#[test]
fn importing_again_reads_the_chains_only_when_it_has_to() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let import_again_after = |sql: &str| {
		alter_core_db(directory.path(), sql);
		import_paying(&directory, importable_descriptor("testnet"))
			.expect("the stack imports again");
		asset_hub_symbol(&directory)
	};
	import_paying(&directory, importable_descriptor("testnet")).expect("the stack imports");

	let renamed = r#"
		UPDATE imported_chain_facts
		SET facts = replace(facts, 'TST', 'OLD')
	"#;
	let symbols = [
		import_again_after(renamed),
		import_again_after("DELETE FROM stack_record"),
		import_again_after(
			r#"
				UPDATE imported_chain_facts
				SET facts = '{}'
			"#,
		),
		import_again_after("DELETE FROM imported_chain_facts"),
		import_again_after(
			r#"
				UPDATE imported_chain_facts
				SET facts = replace(replace(facts, 'TST', 'OLD'), '1984', '7')
			"#,
		),
		import_again_after(
			r#"
				UPDATE imported_chain_facts
				SET facts = replace(replace(facts, 'TST', 'OLD'), 'People', 'Web3Storage')
			"#,
		),
	];

	assert_eq!(
		symbols,
		["OLD", "TST", "TST", "TST", "TST", "TST"].map(|symbol| Some(symbol.to_owned()))
	);
}

/// A stored copy can name chains from before they restarted, or nodes that have
/// moved, and an import takes such a copy without a fetch. So when a chain
/// cannot be read, the import fetches the descriptor before it fails. Otherwise
/// every later try would fail on the same copy.
#[test]
fn a_stored_copy_whose_chains_cannot_be_read_is_renewed_before_the_import_fails() {
	let mut old = importable_descriptor("testnet");
	test_chain(&mut old, "People")["genesisHash"] = encode_hex(&[0x77; 32]).into();
	let mut renewed = importable_descriptor("testnet");
	renewed["sequence"] = 2.into();
	let on_moved_nodes = with_nodes(old.clone(), "People", vec![refusing_url()]);
	let import_over = |stored: &Value, served: &Value| {
		let directory = tempfile::tempdir().expect("a temporary directory");
		store_unread(&directory, stored);
		import_paying(&directory, served.clone()).map(|_| asset_hub_symbol(&directory))
	};

	assert_eq!(
		(import_over(&old, &renewed), import_over(&on_moved_nodes, &renewed)),
		(Ok(Some("TST".to_owned())), Ok(Some("TST".to_owned())))
	);
	std::assert_matches!(
		import_over(&old, &old),
		Err(StackImportError::Refused { reason })
			if reason.starts_with("the People chain gave genesis hash ")
	);
}

/// The person already waited for these chains, and the same descriptor would get
/// the same answer.
#[test]
fn chains_are_not_read_again_when_the_server_has_no_other_descriptor() {
	use std::sync::atomic::{AtomicUsize, Ordering};

	let directory = tempfile::tempdir().expect("a temporary directory");
	let (listener, url) = local_node();
	let dials = Arc::new(AtomicUsize::new(0));
	let counted = dials.clone();
	std::thread::spawn(move || {
		while let Ok(_hung_up) = listener.accept() {
			counted.fetch_add(1, Ordering::SeqCst);
		}
	});
	let descriptor = with_nodes(importable_descriptor("testnet"), "People", vec![url]);
	store_unread(&directory, &descriptor);

	std::assert_matches!(
		import_paying(&directory, descriptor),
		Err(StackImportError::Unreachable { .. })
	);
	assert_eq!(dials.load(Ordering::SeqCst), 3, "one read dials a chain's node three times");
}

/// Stores `descriptor` in `directory` as the imported stack's copy, without
/// reading its chains.
fn store_unread(directory: &TempDir, descriptor: &Value) {
	let stack = importing_stack(true, Some(unsigned_link()));
	let ParsedStack { config, imported } = stack.parse().expect("the test config parses");
	let pointer = imported.expect("the link names another stack than the build's");
	let served = serde_json::to_vec(descriptor).expect("a JSON value serialises");
	let fetcher = StackFetcherHost { fetcher: Arc::new(ImportHost { served }) };
	let db = config::open_core_db(directory.path()).expect("the core creates its database");
	let import = config.import(&stack.descriptor, pointer, &db, &fetcher);
	futures::executor::block_on(import).expect("the copy is stored");
}
