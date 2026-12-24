//! What a host knows of an imported stack's chains before it first runs it.
//!
//! The import dials the stack's own RPC nodes, so these serve them on this
//! machine.

use std::{net::TcpListener, sync::LazyLock};

use futures::{SinkExt, executor::block_on};
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::{
	chain::Node,
	native::config::open_core_db,
	stack::{ChainFacts, HeldAsset, Token},
	store::CORE_DB_FILE,
	test_support::{ASSET_HUB_METADATA_BYTES, PEOPLE_METADATA},
};

/// The asset the importable stack's Asset Hub issues.
const ISSUED_ASSET: u32 = 1984;

/// The chains of the importable stack: each one's role and the byte its genesis
/// hash repeats.
const CHAINS: [(&str, u8); 4] =
	[("Relay", 0x01), ("AssetHub", 0xce), ("People", 0xa3), ("Bulletin", 0xbd)];

/// The URL each chain of the importable stack is served at, by role, for as
/// long as the test process runs.
static NODE_URLS: LazyLock<HashMap<&str, String>> = LazyLock::new(|| {
	CHAINS
		.into_iter()
		.map(|(role, genesis)| {
			let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
			let url = format!("ws://{}", listener.local_addr().expect("a bound address"));
			std::thread::spawn(move || serve_node(listener, role, [genesis; 32]));
			(role, url)
		})
		.collect()
});

/// `descriptor` with every chain served by the nodes of this module.
pub fn served(mut descriptor: serde_json::Value) -> serde_json::Value {
	for chain in descriptor["chains"].as_array_mut().expect("chains is an array") {
		let role = chain["role"].as_str().expect("a chain has a role");
		chain["rpc"] = serde_json::json!([NODE_URLS[role]]);
	}
	descriptor
}

/// Answers each connection to `listener` as a fresh node of the chain in `role`.
fn serve_node(listener: TcpListener, role: &'static str, genesis: [u8; 32]) {
	let runtime = tokio::runtime::Builder::new_current_thread()
		.enable_all()
		.build()
		.expect("a runtime for the node");
	listener.set_nonblocking(true).expect("the listener turns nonblocking");
	runtime.block_on(async {
		let listener =
			tokio::net::TcpListener::from_std(listener).expect("tokio takes the listener");
		while let Ok((stream, _)) = listener.accept().await {
			tokio::spawn(answer(stream, node(role), genesis));
		}
	});
}

/// The node of the chain in `role`.
fn node(role: &str) -> Node {
	let mut node = Node::new(3, 5);
	node.spec_properties = serde_json::json!({ "tokenSymbol": "TST", "tokenDecimals": 10 });
	match role {
		"AssetHub" => {
			node.metadata = ASSET_HUB_METADATA_BYTES;
			let metadata = AssetMetadata {
				deposit: 0,
				name: b"Digital Dollar".to_vec(),
				symbol: b"tUSD".to_vec(),
				decimals: 6,
				is_frozen: false,
			};
			node.store_at_every_block(asset_metadata_key(ISSUED_ASSET), metadata.encode());
		},
		"People" => node.metadata = PEOPLE_METADATA,
		_ => {},
	}
	node
}

/// Answers the JSON-RPC requests on `stream` from `node`, and its genesis hash
/// as `genesis`.
async fn answer(stream: tokio::net::TcpStream, mut node: Node, genesis: [u8; 32]) {
	let mut socket = tokio_tungstenite::accept_async(stream).await.expect("a WebSocket handshake");
	while let Some(Ok(message)) = socket.next().await {
		let Message::Text(request) = message else { continue };
		let call: serde_json::Value = serde_json::from_str(&request).expect("a JSON-RPC request");
		let frames = if call["method"] == "chainSpec_v1_genesisHash" {
			let genesis = format!("0x{}", hex::encode(genesis));
			let answer =
				serde_json::json!({ "jsonrpc": "2.0", "id": call["id"], "result": genesis });
			vec![answer.to_string()]
		} else {
			node.respond(&request)
		};
		for frame in frames {
			if socket.send(Message::Text(frame)).await.is_err() {
				return;
			}
		}
	}
}

/// The descriptor of a stack that pays in [`ISSUED_ASSET`].
fn paying_descriptor() -> serde_json::Value {
	let mut descriptor = importable_descriptor("testnet");
	descriptor["assets"] = serde_json::json!([
		{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": ISSUED_ASSET },
	]);
	descriptor
}

/// What the app gets of the stack imported into `directory`, by role, when no
/// core ever ran it.
fn facts_before_the_first_start(directory: &std::path::Path) -> BTreeMap<String, ChainFacts> {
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

	import(importing_stack(true, Some(unsigned_link())), directory.path(), paying_descriptor())
		.expect("the stack imports");

	let chain = |address_prefix| ChainFacts {
		native_token: Token::try_new("TST".to_owned(), 10),
		address_prefix: Some(address_prefix),
		payment_asset: None,
	};
	let paid_in = HeldAsset {
		asset_id: 65,
		token: Token::try_new("tUSD".to_owned(), 6).expect("tUSD is within a token's limits"),
		pallet: "Assets".to_owned(),
		key: "0x010300a10f043205011f".to_owned(),
	};
	assert_eq!(
		facts_before_the_first_start(directory.path()),
		BTreeMap::from([
			("AssetHub".to_owned(), chain(0)),
			("Bulletin".to_owned(), chain(0)),
			("People".to_owned(), ChainFacts { payment_asset: Some(paid_in), ..chain(42) }),
			("Relay".to_owned(), chain(0)),
		])
	);
}

/// Imports the stack serving `descriptor` into `directory`.
fn import_paying(
	directory: &tempfile::TempDir,
	descriptor: serde_json::Value,
) -> Result<StackImport, StackImportError> {
	import(importing_stack(true, Some(unsigned_link())), directory.path(), descriptor)
}

/// Runs `sql` on the core database in `directory`, outside the core, whose own
/// connection drops nothing from the schema.
fn alter_core_db(directory: &tempfile::TempDir, sql: &str) {
	drop(open_core_db(directory.path()).expect("the core creates its database"));
	let file = directory.path().join(CORE_DB_FILE);
	let connection = rusqlite::Connection::open(file).expect("the core database opens");
	connection
		.busy_timeout(std::time::Duration::from_secs(5))
		.expect("a wait for the core's connections");
	connection.execute_batch(sql).expect("the statement runs");
}

/// Why the app cannot start the stack imported into `directory`, `None` when it
/// can.
fn start_failure(directory: &tempfile::TempDir) -> Option<NativeRuntimeConfigError> {
	importing_stack(true, Some(unsigned_link()))
		.launch_services(Some(directory.path().to_string_lossy().into_owned()))
		.err()
}

/// Asset Hub's token as the app gets it for the stack in `directory`.
fn asset_hub_symbol(directory: &tempfile::TempDir) -> Option<String> {
	let facts = facts_before_the_first_start(directory.path());
	Some(facts.get("AssetHub")?.native_token.as_ref()?.symbol().to_owned())
}

/// A URL of this machine that refuses every connection.
fn refusing_url() -> String {
	let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
	format!("ws://{}", listener.local_addr().expect("a bound address"))
}

/// Sets the nodes of the chain in `role` to `rpc`.
fn with_nodes(
	mut descriptor: serde_json::Value,
	role: &str,
	rpc: Vec<String>,
) -> serde_json::Value {
	let chains = descriptor["chains"].as_array_mut().expect("chains is an array");
	let chain = chains
		.iter_mut()
		.find(|chain| chain["role"] == role)
		.expect("the chain is there");
	chain["rpc"] = rpc.into();
	descriptor
}

/// An app that started without the payment asset would have no wallet until it
/// is restarted, and nothing would tell the person why. So the import says which
/// chain it could not read and stores nothing, and trying again later works. An
/// asset that is not on its chain is the stack's fault, which trying again does
/// not fix.
#[test]
fn a_stack_whose_chains_cannot_be_read_is_not_imported() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let people_down = with_nodes(paying_descriptor(), "People", vec![refusing_url()]);
	let mut paying_in_nothing = paying_descriptor();
	paying_in_nothing["assets"][0]["id"] = (ISSUED_ASSET + 1).into();

	std::assert_matches!(
		import_paying(&directory, people_down),
		Err(StackImportError::Unreachable { reason })
			if reason.starts_with("the People chain cannot be read: ")
	);
	assert_eq!(
		(
			import_paying(&directory, paying_in_nothing),
			start_failure(&directory),
			import_paying(&directory, paying_descriptor()).map(|_| ()),
			start_failure(&directory),
		),
		(
			Err(StackImportError::Refused {
				reason:
					"the payment asset cannot be read: Assets holds no asset 1985 with a symbol"
						.to_owned(),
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
	let relay = vec![refusing_url(), node("Relay")];
	let people = vec![node("People"), refusing_url()];
	let descriptor = with_nodes(with_nodes(paying_descriptor(), "Relay", relay), "People", people);

	import_paying(&directory, descriptor).expect("each chain has a node that works");
}

/// A stack the app can start has its facts, so when the disk takes only one of
/// the two, the import fails and the app cannot start the stack. Once the disk
/// works again, importing again gives both.
#[test]
fn an_import_that_cannot_store_everything_leaves_no_stack_to_start() {
	let refused = |table: &str| StackImportError::NotStored { reason: format!("{table} is full") };
	let import_with_full = |fill: &str| {
		let directory = tempfile::tempdir().expect("a temporary directory");
		alter_core_db(&directory, fill);
		let failed = import_paying(&directory, paying_descriptor()).err();
		let start = start_failure(&directory);
		alter_core_db(&directory, "DROP TRIGGER full");
		import_paying(&directory, paying_descriptor()).expect("the disk works again");
		(failed, start, asset_hub_symbol(&directory))
	};

	let facts_full = import_with_full(
		"CREATE TRIGGER full BEFORE INSERT ON imported_chain_facts
		 BEGIN SELECT RAISE(ABORT, 'imported_chain_facts is full'); END",
	);
	let records_full = import_with_full(
		"CREATE TRIGGER full BEFORE INSERT ON stack_record
		 BEGIN SELECT RAISE(ABORT, 'stack_record is full'); END",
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
	let silent = TcpListener::bind("127.0.0.1:0").expect("a free port");
	let silent_url = format!("ws://{}", silent.local_addr().expect("a bound address"));
	let waiting = with_nodes(paying_descriptor(), "People", vec![silent_url]);
	let fetcher =
		Arc::new(ImportHost { served: serde_json::to_vec(&waiting).expect("a JSON value") });
	let stack = importing_stack(true, Some(unsigned_link()));
	let import = stack.import_stack(directory.path().to_string_lossy().into_owned(), fetcher);
	let connected = std::thread::spawn(move || silent.accept().map(|(stream, _)| stream));

	let given_up = block_on(async {
		let import = std::pin::pin!(import);
		let connected = std::pin::pin!(async {
			while !connected.is_finished() {
				futures_timer::Delay::new(std::time::Duration::from_millis(5)).await;
			}
		});
		matches!(
			futures::future::select(import, connected).await,
			futures::future::Either::Right(_)
		)
	});

	assert!(given_up, "the import waits for the People chain until the person gives up");
	assert_eq!(start_failure(&directory), Some(NativeRuntimeConfigError::NotImported));
	import_paying(&directory, paying_descriptor()).expect("the next import works");
	assert_eq!(asset_hub_symbol(&directory), Some("TST".to_owned()));
}

/// A person can scan a stack's link again, also with its chains down, so an
/// import that has the stack and its facts reads nothing. It reads the chains
/// again when it fetched the descriptor, which can name new chains, and when the
/// facts are missing, do not read, or lack the payment asset or a chain, as
/// after a refresh that changed one.
#[test]
fn importing_again_reads_the_chains_only_when_it_has_to() {
	let directory = tempfile::tempdir().expect("a temporary directory");
	let import_again_after = |sql: &str| {
		alter_core_db(&directory, sql);
		import_paying(&directory, paying_descriptor()).expect("the stack imports again");
		asset_hub_symbol(&directory)
	};
	import_paying(&directory, paying_descriptor()).expect("the stack imports");

	let renamed = "UPDATE imported_chain_facts SET facts = replace(facts, 'TST', 'OLD')";
	let symbols = [
		import_again_after(renamed),
		import_again_after("DELETE FROM stack_record"),
		import_again_after("UPDATE imported_chain_facts SET facts = '{}'"),
		import_again_after("DELETE FROM imported_chain_facts"),
		import_again_after(
			"UPDATE imported_chain_facts SET facts = replace(replace(facts, 'TST', 'OLD'), '1984', '7')",
		),
		import_again_after(
			"UPDATE imported_chain_facts SET facts = replace(replace(facts, 'TST', 'OLD'), 'People', 'Web3Storage')",
		),
	];

	assert_eq!(
		symbols,
		["OLD", "TST", "TST", "TST", "TST", "TST"].map(|symbol| Some(symbol.to_owned()))
	);
}
