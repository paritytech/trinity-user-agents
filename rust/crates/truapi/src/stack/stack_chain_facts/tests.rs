use std::{collections::BTreeSet, sync::Mutex};

use futures::{
	executor::block_on,
	future::{Either, select},
};
use serde_json::{Value, json};
use trinity_stack::Descriptor;

use super::*;
use crate::{
	chain::Node,
	stack::{HeldAsset, HostChain, PaymentAsset, fixtures},
	test_support::{
		PEOPLE_METADATA, ScriptedProvider, extract_id, local_node, published_test_descriptor_at,
	},
	time::RecordingTimer,
};

/// What a read waits before it asks a chain's nodes again.
const PAUSES: Backoff = Backoff::new(Duration::from_secs(5), Duration::from_secs(10));

/// The file a build ships for the stack `0xkey`, as `stacks/chain-facts/`
/// holds it.
fn nightly_file() -> Value {
	json!({
		"stack": "0xkey",
		"chains": {
			"AssetHub": {
				"nativeToken": { "symbol": "PAS", "decimals": 10 },
				"addressPrefix": 0,
			},
			"People": { "addressPrefix": 42 },
		},
		"paymentAsset": {
			"pallet": "Assets",
			"id": 50000413,
			"issuerParaId": 1500,
			"palletIndex": 50,
			"token": { "symbol": "pUSD", "decimals": 6 },
		},
	})
}

fn parse(file: &Value) -> Result<StackChainFacts, serde_json::Error> {
	StackChainFacts::parse(file.to_string().as_bytes())
}

/// A testnet restarts every few days, and a host left without these facts
/// after a restart would have no asset to pay in until the core has read the
/// new chains. A host that took them for another stack, or for another asset
/// its stack now pays in, would name and format the wrong token.
#[test]
fn facts_outlive_a_restart_and_are_given_for_no_other_stack_or_asset() {
	let bundled = parse(&nightly_file()).expect("the file parses");
	let paying_in_another_asset = StackServices {
		payment_asset: Some(PaymentAsset { id: 7, ..fixtures::nightly_pusd() }),
		..fixtures::nightly("0xkey:first")
	};

	let facts = |people_pusd: Option<HeldAsset>| {
		let asset_hub = ChainFacts {
			native_token: Some(fixtures::token("PAS", 10)),
			address_prefix: Some(0),
			payment_asset: None,
		};
		let people =
			ChainFacts { native_token: None, address_prefix: Some(42), payment_asset: people_pusd };
		HashMap::from([("AssetHub".to_owned(), asset_hub), ("People".to_owned(), people)])
	};
	assert_eq!(
		[
			fixtures::nightly("0xkey:restarted"),
			paying_in_another_asset,
			fixtures::nightly("0xkey2:first")
		]
		.map(|services| bundled.facts_of(&services)),
		[facts(Some(fixtures::held_pusd())), facts(None), HashMap::new()]
	);
}

/// An unsigned stack's id is its URL, and another stack's URL can go on after it
/// with a colon. A host that took that stack's chains for the bundled stack's
/// would show its amounts and addresses in the bundled stack's formats.
#[test]
fn facts_are_given_only_to_the_stack_with_exactly_their_id() {
	let bundled = parse(&nightly_file()).expect("the file parses");
	let descriptor: Descriptor =
		serde_json::from_value(published_test_descriptor_at(1)).expect("a test descriptor parses");
	let chains_with_facts = |stack_id: &str| {
		let chains = HostChain::of_stack(stack_id, &descriptor);
		bundled.facts_of(&fixtures::services(chains, Vec::new())).len()
	};

	assert_eq!(["0xkey", "0xkey:more"].map(chains_with_facts), [2, 0]);
}

/// The app formats amounts and addresses with these values, so a file with
/// ones no chain could have is refused rather than shown.
#[test]
fn a_token_or_a_prefix_outside_the_limits_is_refused() {
	let mut long_decimals = nightly_file();
	long_decimals["chains"]["AssetHub"]["nativeToken"]["decimals"] = 39.into();
	let mut high_prefix = nightly_file();
	high_prefix["chains"]["People"]["addressPrefix"] = 16384.into();

	assert!(parse(&long_decimals).is_err(), "a token has at most 38 decimals");
	assert!(parse(&high_prefix).is_err(), "SS58 holds prefixes up to 16383");
}

/// Reads `services`, whose chains are those of [`fixtures::nightly`], from
/// scripted nodes. Only Asset Hub's node holds pUSD, and it names PAS as its
/// token. The People node gives `people` as its spec's properties, or an error
/// for `None`, and `people_genesis` as its genesis hash.
fn read(
	services: &StackServices,
	people: Option<Value>,
	people_genesis: [u8; 32],
) -> Result<StackChainFacts, String> {
	let provider = Arc::new(scripted(people, people_genesis));
	read_over(services, |_, _| provider.clone())
}

/// Reads `services` over the provider `nodes` gives for a chain and the number
/// of its node.
fn read_over(
	services: &StackServices,
	nodes: impl Fn(&HostChain, usize) -> Arc<ScriptedProvider>,
) -> Result<StackChainFacts, String> {
	read_pausing_on(&RecordingTimer::default(), services, nodes).map_err(|error| error.to_string())
}

/// [`read_over`], pausing on `timer`.
fn read_pausing_on(
	timer: &RecordingTimer,
	services: &StackServices,
	nodes: impl Fn(&HostChain, usize) -> Arc<ScriptedProvider>,
) -> Result<StackChainFacts, ChainFactsReadError> {
	let connect =
		|chain: &HostChain, node| ChainRuntime::new(nodes(chain, node), Spawner::for_test());
	let limit = Duration::from_secs(60);
	block_on(StackChainFacts::read(services, limit, PAUSES, timer, connect))
}

/// The nodes [`read`] describes.
fn scripted(people: Option<Value>, people_genesis: [u8; 32]) -> ScriptedProvider {
	let mut asset_hub = Node::new(3, 5);
	asset_hub.genesis_hash = fixtures::ASSET_HUB;
	asset_hub.spec_properties = json!({ "tokenSymbol": "PAS", "tokenDecimals": 10 });
	fixtures::issue_pusd(&mut asset_hub, fixtures::nightly_pusd().id);
	let mut people_node = Node::new(3, 5);
	people_node.genesis_hash = people_genesis;
	people_node.metadata = PEOPLE_METADATA;
	let (asset_hub, people_node) = (Mutex::new(asset_hub), Mutex::new(people_node));
	ScriptedProvider::per_chain(move |genesis_hash, request| {
		let parsed: Value = serde_json::from_str(request).expect("a JSON-RPC request");
		let is_people = genesis_hash == fixtures::PEOPLE;
		let (key, answer) = match parsed["method"].as_str() {
			Some("chainSpec_v1_properties") if is_people => match &people {
				Some(properties) => ("result", properties.clone()),
				None => ("error", json!({ "code": -32000, "message": "no spec" })),
			},
			_ => {
				let node = if is_people { &people_node } else { &asset_hub };
				return node.lock().unwrap().respond(request);
			},
		};
		vec![json!({ "jsonrpc": "2.0", "id": parsed["id"], key: answer }).to_string()]
	})
}

/// Which node of a chain is down differs by chain, and a phone on a slow link
/// cannot read every chain twice in the time a person waits. So a chain moves
/// on by itself, and one that was read is not read again.
#[test]
fn only_a_chain_whose_node_failed_is_read_again() {
	let asked = Mutex::new(Vec::new());
	let up = Arc::new(scripted(Some(json!({})), fixtures::PEOPLE));
	let people_down = Arc::new(scripted(None, fixtures::PEOPLE));

	let read = read_over(&with_nodes(&["wss://node.example"; 2]), |chain, node| {
		asked.lock().unwrap().push((chain.role.clone(), node));
		if node == 0 { people_down.clone() } else { up.clone() }
	})
	.expect("the People chain's second node answers");

	let mut asked = asked.into_inner().unwrap();
	asked.sort();
	assert_eq!(
		asked,
		[("AssetHub", 0), ("People", 0), ("People", 1)].map(|(role, node)| (role.to_owned(), node))
	);
	assert_eq!(
		serde_json::from_str::<Value>(&read.to_file()).expect("a JSON file"),
		nightly_file()
	);
}

/// `nightly` with `rpc` as the nodes of each chain.
fn with_nodes(rpc: &[&str]) -> StackServices {
	let mut services = fixtures::nightly("0xkey:first");
	for chain in &mut services.chains {
		chain.rpc = rpc.iter().map(ToString::to_string).collect();
	}
	services
}

/// Previewnet lists one node for Asset Hub and one for People. A node that
/// restarts is still down when it is asked again at once, so the read waits
/// first.
#[test]
fn a_chain_with_one_node_is_asked_again_after_a_pause() {
	let up = Arc::new(scripted(Some(json!({})), fixtures::PEOPLE));
	let people_down = Arc::new(scripted(None, fixtures::PEOPLE));
	let read_with_people_down_for = |failures: usize| {
		let (timer, asked) = (RecordingTimer::default(), Mutex::new(0));
		let read = read_pausing_on(&timer, &with_nodes(&["wss://node.example"]), |chain, _| {
			let mut asked = asked.lock().unwrap();
			*asked += usize::from(chain.role == "People");
			if *asked <= failures { people_down.clone() } else { up.clone() }
		});
		(read.is_ok(), asked.into_inner().unwrap(), timer.waits())
	};

	let pauses = vec![Duration::from_secs(5), Duration::from_secs(10)];
	assert_eq!(
		[2, 3].map(read_with_people_down_for),
		[(true, 3, pauses.clone()), (false, 3, pauses)]
	);
}

/// A stack can list many nodes with most of them down, and the read goes on to
/// the one that answers.
#[test]
fn every_node_of_a_chain_is_tried() {
	let up = Arc::new(scripted(Some(json!({})), fixtures::PEOPLE));
	let people_down = Arc::new(scripted(None, fixtures::PEOPLE));

	let read = read_over(&with_nodes(&["wss://node.example"; 5]), |_, node| {
		if node < 4 { people_down.clone() } else { up.clone() }
	});

	assert!(read.is_ok(), "the fifth node answers: {read:?}");
}

/// A node that still syncs has not reached the block that made the asset, and
/// a down one says nothing of it. So the stack is at fault only when all its
/// nodes lack the asset, and then a person is not kept waiting for more reads.
#[test]
fn an_asset_is_missing_only_when_every_node_lacks_it() {
	let up = Arc::new(scripted(Some(json!({})), fixtures::PEOPLE));
	let asset_hub_down = Arc::new(ScriptedProvider::per_chain(move |genesis_hash, request| {
		let id = extract_id(request).expect("a JSON-RPC request");
		assert_eq!(genesis_hash, fixtures::ASSET_HUB);
		let error = json!({ "code": -32000, "message": "down" });
		vec![json!({ "jsonrpc": "2.0", "id": id, "error": error }).to_string()]
	}));
	let read_missing = |is_down_at: fn(usize) -> bool| {
		let mut services = with_nodes(&["wss://node.example"; 2]);
		services.payment_asset.as_mut().expect("nightly pays in pUSD").id += 1;
		let asked = Mutex::new(0);
		let read = read_pausing_on(&RecordingTimer::default(), &services, |chain, _| {
			if chain.role != "AssetHub" {
				return up.clone();
			}
			let mut asked = asked.lock().unwrap();
			*asked += 1;
			if is_down_at(*asked) { asset_hub_down.clone() } else { up.clone() }
		});
		let is_permanent = read.expect_err("no node has the asset").is_permanent();
		(is_permanent, asked.into_inner().unwrap())
	};

	let outcomes = [
		read_missing(|_| false),
		read_missing(|asked| asked == 1),
		read_missing(|asked| asked % 2 == 1),
		read_missing(|asked| asked % 2 == 0),
	];
	assert_eq!(outcomes, [(true, 2), (true, 4), (false, 6), (false, 6)]);
}

/// What the refresh job writes is what a build parses. The file names the
/// payment asset as the stack does, since a new install pays in it as the file
/// describes it. A chain whose spec names no token is still written, for its
/// address prefix.
#[test]
fn a_written_file_holds_what_the_chains_say() {
	let services = fixtures::nightly("0xkey:first");
	let read = read(&services, Some(json!({})), fixtures::PEOPLE).expect("both chains answer");

	assert_eq!(
		serde_json::from_str::<Value>(&read.to_file()).expect("a JSON file"),
		nightly_file()
	);
	assert_eq!(StackChainFacts::parse(read.to_file().as_bytes()).expect("the file parses"), read);
}

/// A stack need not name a payment asset, and a new install on such a stack
/// still needs its tokens and prefixes.
#[test]
fn a_stack_without_a_payment_asset_gets_a_file_without_one() {
	let services = StackServices { payment_asset: None, ..fixtures::nightly("0xkey:first") };
	let read = read(&services, Some(json!({})), fixtures::PEOPLE).expect("both chains answer");

	let mut expected = nightly_file();
	expected.as_object_mut().expect("the file is an object").remove("paymentAsset");
	assert_eq!(serde_json::from_str::<Value>(&read.to_file()).expect("a JSON file"), expected);
}

/// A file without one of the chains would leave a new install without that
/// chain's token until the core reads it, and nobody would know, so the job
/// fails and names the chain.
#[test]
fn a_chain_that_cannot_be_read_fails_the_read_by_name() {
	let error = read(&fixtures::nightly("0xkey:first"), None, fixtures::PEOPLE)
		.expect_err("People gives no properties");

	assert!(
		error.starts_with("the People chain cannot be read: "),
		"whoever reads the job's log has to see which chain failed: {error}"
	);
}

/// A node that serves another chain, as one does after a testnet restarted,
/// would have the job write that chain's token and prefix for every new
/// install. The stack is at fault only when all its nodes serve another chain,
/// since a node that is down may still serve the right one.
#[test]
fn a_node_of_another_chain_fails_the_read() {
	let restarted = [0xa2; 32];
	let on_another_chain = Arc::new(scripted(Some(json!({})), restarted));
	let people_down = Arc::new(scripted(None, fixtures::PEOPLE));
	let read_with_second = |second: &Arc<ScriptedProvider>| {
		let services = with_nodes(&["wss://node.example"; 2]);
		let error = read_pausing_on(&RecordingTimer::default(), &services, |_, node| {
			if node == 0 { on_another_chain.clone() } else { second.clone() }
		})
		.expect_err("no People node is the right chain's");
		(error.is_permanent(), error.to_string())
	};

	let (is_permanent, reason) = read_with_second(&people_down);
	assert!(
		!is_permanent && reason.starts_with("the People chain cannot be read: "),
		"the failure is the one of the node that is down: {reason}"
	);
	assert_eq!(
		read_with_second(&on_another_chain),
		(
			true,
			StackMismatch::GenesisHash {
				role: "People".to_owned(),
				named: fixtures::PEOPLE,
				answered: restarted,
			}
			.to_string(),
		)
	);
}

/// A person waits on an import, and a node can take a connection and then say
/// nothing, so the read has to end by itself.
#[test]
fn a_chain_that_never_answers_ends_the_read() {
	let (_silent, url) = local_node();
	let waited = Duration::from_millis(20);
	let runtime = node_runtime();

	let read = block_on(StackChainFacts::read_from_nodes(
		with_nodes(&[&url]),
		waited,
		PAUSES,
		Spawner::new(runtime.handle().clone()),
	));

	std::assert_matches!(read, Err(ChainFactsReadError::TimedOut { waited: limit, .. }) if limit == waited);
}

/// The Tokio runtime [`StackChainFacts::read_from_nodes`] dials on.
fn node_runtime() -> tokio::runtime::Runtime {
	tokio::runtime::Builder::new_multi_thread()
		.worker_threads(1)
		.enable_all()
		.build()
		.expect("a Tokio runtime")
}

/// If every host started at a chain's first node, that node would serve all the
/// stack's users. So each read starts at a random one.
#[test]
fn a_read_can_start_at_any_node_of_a_chain() {
	use futures::StreamExt;

	let (dialled, dials) = futures::channel::mpsc::unbounded();
	let [first_url, second_url] = ["first", "second"].map(|node| {
		let (listener, url) = local_node();
		let dialled = dialled.clone();
		std::thread::spawn(move || {
			// Each connection stays open and silent, so no read moves on from it.
			let mut open = Vec::new();
			while let Ok(connection) = listener.accept() {
				open.push(connection);
				if dialled.unbounded_send(node).is_err() {
					return;
				}
			}
		});
		url
	});
	let services = with_nodes(&[&first_url, &second_url]);
	let runtime = node_runtime();
	let mut dials = dials.take(64);

	let started_at: BTreeSet<&str> = block_on(async {
		let mut started_at = BTreeSet::new();
		while started_at.len() < 2 {
			let spawner = Spawner::new(runtime.handle().clone());
			let read = StackChainFacts::read_from_nodes(
				services.clone(),
				Duration::from_secs(60),
				PAUSES,
				spawner,
			);
			let Either::Right((Some(node), _)) = select(Box::pin(read), dials.next()).await else {
				break;
			};
			started_at.insert(node);
		}
		started_at
	});

	assert_eq!(started_at, BTreeSet::from(["first", "second"]));
}
