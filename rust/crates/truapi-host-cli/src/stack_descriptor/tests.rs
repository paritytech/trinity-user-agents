use trinity_stack::DEFAULT_LINK_BASE;

use super::*;

#[test]
fn a_key_that_contradicts_the_link_is_refused() {
	let key = format!("0x{}", hex::encode(trinity_stack::public_key(&[7; 32])));
	let other = format!("0x{}", hex::encode(trinity_stack::public_key(&[9; 32])));
	let link = Pointer::new("https://a.example/s.json", Some(&key))
		.unwrap()
		.to_link(DEFAULT_LINK_BASE);
	assert!(pointer_of(&link, Some(&other)).is_err());
	assert_eq!(
		pointer_of(&link, Some(&key)).unwrap().unwrap().key(),
		Pointer::from_link(&link).unwrap().key()
	);
	let unkeyed = Pointer::new("https://a.example/s.json", None)
		.unwrap()
		.to_link(DEFAULT_LINK_BASE);
	let filled = pointer_of(&unkeyed, Some(&key)).unwrap().unwrap();
	assert_eq!(filled.key().map(hex::encode), Some(key[2..].to_owned()));
	assert!(pointer_of("./stack.json", None).unwrap().is_none());
}

#[test]
fn a_link_or_url_breaking_a_rule_says_which_instead_of_reading_a_file() {
	let code = |stack: &str| pointer_of(stack, None).unwrap_err().to_string();
	let plain_http = "polkadotapp://stack?url=http%3A%2F%2Fstack.example%2Fs.json";
	assert!(code(plain_http).contains("invalid-url"), "{}", code(plain_http));
	let short_key = "polkadotapp://stack?key=0x12&url=https%3A%2F%2Fstack.example%2Fs.json";
	assert!(code(short_key).contains("invalid-hex"), "{}", code(short_key));
	assert!(code("http://stack.example/s.json").contains("invalid-url"));
	let app_link = "https://app.example/open?url=https%3A%2F%2Fstack.example%2Fs.json";
	assert_eq!(
		pointer_of(app_link, None).unwrap().unwrap().url().as_str(),
		"https://stack.example/s.json"
	);
}

/// A server that answers with an error status gives no descriptor, and the
/// reason names the status, so a moved descriptor reads apart from a server
/// that does not answer. This server never sends the rest of its error page,
/// so the test also shows that the fetch does not wait for it.
#[tokio::test]
async fn test_fetch_http_status_error() {
	use tokio::io::{AsyncReadExt, AsyncWriteExt};

	let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
	let url = format!("http://{}/stack.json", listener.local_addr().unwrap());
	tokio::spawn(async move {
		let (mut socket, _) = listener.accept().await.unwrap();
		let mut request = [0; 1024];
		let _ = socket.read(&mut request).await;
		let response = "HTTP/1.1 404 Not Found\r\nContent-Length: 1000\r\n\r\n<html>";
		socket.write_all(response.as_bytes()).await.unwrap();
		std::future::pending::<()>().await;
	});
	let error = fetch(&url, FETCH_TIMEOUT).await.expect_err("404 accepted");
	let closed_port_error = fetch("http://127.0.0.1:9/stack.json", FETCH_TIMEOUT)
		.await
		.expect_err("closed port accepted");
	assert_eq!(
		(error.to_string(), closed_port_error.to_string().contains("404")),
		("HTTP 404".to_string(), false)
	);
}

/// A descriptor with every role, the `dub`, `turn`, `ipfs-gateway`, `hop` and `web-gateway`
/// services and a `popController`, edited.
fn stack_descriptor(edit: impl FnOnce(&mut serde_json::Value)) -> Descriptor {
	let chain = |role: &str, byte: &str, para_id: Option<u32>| {
		let mut chain = serde_json::json!({
			"role": role,
			"genesisHash": format!("0x{}", byte.repeat(32)),
			"rpc": [format!("ws://127.0.0.1:99{byte}")],
		});
		if let Some(para_id) = para_id {
			chain["paraId"] = para_id.into();
		}
		chain
	};
	let mut document = serde_json::json!({
		"$v": 1, "sequence": 1, "generation": "g1", "id": "local", "name": "Local",
		"network": "local", "tld": "paseo",
		"services": [
			{ "kind": "dub", "urls": ["http://127.0.0.1:8080/"] },
			{ "kind": "turn", "urls": ["http://127.0.0.1:8090/"] },
			{ "kind": "ipfs-gateway", "urls": ["http://127.0.0.1:8100/ipfs/"] },
			{ "kind": "hop", "urls": ["ws://127.0.0.1:8110/"] },
			{ "kind": "web-gateway", "urls": ["https://paseo.example/"] },
		],
		"dotns": { "popController": format!("0x{}", "ab".repeat(20)) },
		"chains": [
			chain("Relay", "01", None),
			chain("People", "02", Some(1004)),
			chain("AssetHub", "03", Some(1000)),
			chain("Bulletin", "04", Some(1010)),
		],
	});
	edit(&mut document);
	Descriptor::from_json(document).unwrap()
}

/// A `lightSpec` whose `sha256` repeats `byte`.
fn light_spec(byte: &str) -> serde_json::Value {
	let sha256 = format!("0x{}", byte.repeat(32));
	serde_json::json!({ "url": "https://spec.example/light.json", "sha256": sha256 })
}

/// An edit to a descriptor's JSON.
type DescriptorEdit = Box<dyn FnOnce(&mut serde_json::Value)>;

/// `stack bundle --skip-same-projection` replaces a bundled copy when any field
/// the CLI or the core reads changes, since the host builds ship that copy, and
/// when a light spec the binary ships does.
#[test]
fn test_reads_same_by_field() {
	let base = stack_descriptor(|_| {});
	let people = |edit: fn(&mut serde_json::Value)| {
		move |descriptor: &mut serde_json::Value| edit(&mut descriptor["chains"][1])
	};
	let differs: [(&str, DescriptorEdit); 16] = [
		("id", Box::new(|descriptor| descriptor["id"] = "other".into())),
		("network", Box::new(|descriptor| descriptor["network"] = "other".into())),
		("tld", Box::new(|descriptor| descriptor["tld"] = "testnet".into())),
		("generation", Box::new(|descriptor| descriptor["generation"] = "g2".into())),
		(
			"dub",
			Box::new(|descriptor| {
				descriptor["services"][0]["urls"] = serde_json::json!(["http://127.0.0.1:8081/"]);
			}),
		),
		(
			"turn",
			Box::new(|descriptor| {
				descriptor["services"][1]["urls"] = serde_json::json!(["http://127.0.0.1:8091/"]);
			}),
		),
		(
			"ipfs-gateway",
			Box::new(|descriptor| {
				descriptor["services"][2]["urls"] =
					serde_json::json!(["http://127.0.0.1:8101/ipfs/"]);
			}),
		),
		(
			"hop",
			Box::new(|descriptor| {
				descriptor["services"][3]["urls"] = serde_json::json!(["ws://127.0.0.1:8111/"]);
			}),
		),
		(
			"web-gateway",
			Box::new(|descriptor| {
				descriptor["services"][4]["urls"] = serde_json::json!(["https://moved.example/"]);
			}),
		),
		(
			"popController",
			Box::new(|descriptor| {
				descriptor["dotns"]["popController"] = format!("0x{}", "cd".repeat(20)).into();
			}),
		),
		(
			"contracts",
			Box::new(|descriptor| {
				descriptor["contracts"] =
					serde_json::json!({ "accountDataStore": format!("0x{}", "22".repeat(20)) });
			}),
		),
		(
			"role genesis",
			Box::new(people(|chain| {
				chain["genesisHash"] = format!("0x{}", "05".repeat(32)).into()
			})),
		),
		("role paraId", Box::new(people(|chain| chain["paraId"] = 1005.into()))),
		(
			"role rpc",
			Box::new(people(|chain| {
				chain["rpc"].as_array_mut().unwrap().push("ws://127.0.0.1:9999".into());
			})),
		),
		(
			"role first rpc",
			Box::new(people(|chain| chain["rpc"] = serde_json::json!(["ws://127.0.0.1:9998"]))),
		),
		(
			"relay rpc",
			Box::new(|descriptor| {
				descriptor["chains"][0]["rpc"]
					.as_array_mut()
					.unwrap()
					.push("ws://127.0.0.1:9997".into());
			}),
		),
	];
	let light_specs: [(&str, DescriptorEdit); 2] = [
		("role light spec", Box::new(people(|chain| chain["lightSpec"] = light_spec("06")))),
		(
			"relay light spec",
			Box::new(|descriptor| descriptor["chains"][0]["lightSpec"] = light_spec("07")),
		),
	];
	let noticed = |edits: Vec<(&'static str, DescriptorEdit)>| {
		edits
			.into_iter()
			.map(|(field, edit)| {
				let edited = stack_descriptor(edit);
				(field, !reads_same(&base, &edited), !bundles_same(&base, &edited))
			})
			.collect::<Vec<_>>()
	};
	assert_eq!(
		noticed(differs.into_iter().collect()),
		[
			("id", true, true),
			("network", true, true),
			("tld", true, true),
			("generation", true, true),
			("dub", true, true),
			("turn", true, true),
			("ipfs-gateway", true, true),
			("hop", true, true),
			("web-gateway", true, true),
			("popController", true, true),
			("contracts", true, true),
			("role genesis", true, true),
			("role paraId", true, true),
			("role rpc", true, true),
			("role first rpc", true, true),
			("relay rpc", true, true),
		]
	);
	assert_eq!(
		noticed(light_specs.into_iter().collect()),
		[("role light spec", false, true), ("relay light spec", false, true)]
	);

	let renamed = stack_descriptor(|descriptor| {
		descriptor["name"] = "Renamed".into();
		descriptor["sequence"] = 2.into();
	});
	assert!(bundles_same(&base, &renamed));
}

/// A build that allows its stack reserved values refuses every published copy that changes a field
/// its bundled copy pins, and each host decides which of its stacks it allows them. So a pinned
/// field the CLI does not read rewrites the bundle of any stack, a testnet's included. An empty
/// list names nothing, so writing one leaves the bundle in place.
#[test]
fn a_pinned_field_rewrites_the_bundle_of_any_stack() {
	let pinned_changes: [fn(&mut serde_json::Value); 5] = [
		|descriptor| {
			descriptor["chains"][0]["genesisHash"] = format!("0x{}", "08".repeat(32)).into()
		},
		|descriptor| {
			descriptor["chains"].as_array_mut().unwrap().push(serde_json::json!({
				"role": "Collectives",
				"genesisHash": format!("0x{}", "09".repeat(32)),
				"paraId": 1001,
				"rpc": ["ws://127.0.0.1:9909"],
			}));
		},
		|descriptor| {
			descriptor["assets"] = serde_json::json!([
				{ "role": "payment", "chain": "AssetHub", "pallet": "Assets", "id": 1984 },
			]);
		},
		|descriptor| descriptor["dotns"]["storeFactory"] = format!("0x{}", "cd".repeat(20)).into(),
		|descriptor| {
			descriptor["coinage"] = serde_json::json!({ "chain": "People", "instance": 0 });
		},
	];
	let assets_written_empty: fn(&mut serde_json::Value) =
		|descriptor| descriptor["assets"] = serde_json::json!([]);
	let rewritten = |change: fn(&mut serde_json::Value)| {
		!bundles_same(&stack_descriptor(|_| {}), &stack_descriptor(change))
	};

	assert_eq!(
		(pinned_changes.map(rewritten), rewritten(assets_written_empty)),
		([true; 5], false)
	);
}

/// A source and its fork can both be local files with one descriptor `id`. If
/// every local file were one stack, the CLI would keep their state in one
/// directory and the fork would read the source's session.
#[test]
fn two_local_files_are_two_stacks_and_one_file_is_one() {
	let directory = tempfile::tempdir().expect("tempdir");
	let write = |name: &str| {
		let path = directory.path().join(name);
		let bytes = serde_json::to_vec(&stack_descriptor(|_| {})).expect("descriptor is JSON");
		std::fs::write(&path, bytes).expect("descriptor file is written");
		path
	};
	let (source, fork) = (write("source.json"), write("fork.json"));
	let respelled = directory.path().join(".").join("source.json");
	let id = |path: std::path::PathBuf| {
		let path = path.to_str().expect("temporary path is UTF-8").to_owned();
		local_file_id(&path).expect("a local file has an id")
	};

	let (source_id, fork_id, respelled_id) = (id(source), id(fork), id(respelled));
	assert_eq!((source_id == fork_id, source_id == respelled_id), (false, true));
}

/// A fifo's path can carry any descriptor, so naming the stack by it would put
/// every descriptor sent through it in one state directory. It is refused,
/// with what to do instead. Its id is asked for without reading it, so the
/// test does not wait for a writer.
#[cfg(unix)]
#[test]
fn a_local_stack_that_is_not_a_regular_file_is_refused() {
	let directory = tempfile::tempdir().expect("tempdir");
	let fifo = directory.path().join("stack.fifo");
	let created = std::process::Command::new("mkfifo").arg(&fifo).status().expect("run mkfifo");
	assert!(created.success(), "mkfifo {}", fifo.display());
	let path = fifo.to_str().expect("temporary path is UTF-8");

	assert_eq!(
		local_file_id(path).map_err(|error| error.to_string()),
		Err(format!(
			"{path} is not a regular file, so it cannot name a stack; save the descriptor to a \
			 file and give its path"
		))
	);
}
