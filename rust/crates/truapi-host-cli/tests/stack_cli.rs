//! Process-boundary coverage for `truapi-host stack`: what an operator publishes must open under
//! the key it printed, and `bundle` must never ship an expired copy or lower `sequence`.

use std::{
	fs,
	io::{Read, Write},
	net::TcpListener,
	path::Path,
	process::{Command, Output},
	thread,
};

use sha2::{Digest, Sha256};

fn stack(args: &[&str]) -> Output {
	Command::new(env!("CARGO_BIN_EXE_truapi-host"))
		.arg("stack")
		.args(args)
		.env("TRUAPI_HOST_NO_UPDATE", "1")
		.output()
		.expect("run truapi-host")
}

fn stdout(output: &Output) -> String {
	String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
	String::from_utf8_lossy(&output.stderr).into_owned()
}

/// 2020-01-01T00:00:00Z, long past.
const LONG_AGO: u32 = 1_577_836_800;

/// A stack model the CLI can run on: every role, every service a native app
/// launches with and a `popController`.
fn write_model(dir: &Path, name: &str, expires_at: Option<u32>) -> String {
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
	let mut model = serde_json::json!({
		"id": "local", "name": name, "network": "local", "tld": "paseo",
		"services": [
			{ "kind": "dub", "urls": ["http://127.0.0.1:8080/"] },
			{ "kind": "turn", "urls": ["http://127.0.0.1:8081/"] },
			{ "kind": "ipfs-gateway", "urls": ["http://127.0.0.1:8082/ipfs/"] },
		],
		"dotns": {
			"popController": format!("0x{}", "ab".repeat(20)),
			"contentResolver": format!("0x{}", "cd".repeat(20)),
		},
		"coinage": { "chain": "People", "instance": 0 },
		"chains": [
			chain("Relay", "01", None),
			chain("People", "02", Some(1004)),
			chain("AssetHub", "03", Some(1000)),
			chain("Bulletin", "04", Some(1010)),
		],
	});
	if let Some(expires_at) = expires_at {
		model["expiresAt"] = expires_at.into();
	}
	let path = dir.join(format!("{name}.json"));
	fs::write(&path, model.to_string()).unwrap();
	path.to_str().unwrap().to_owned()
}

/// Publishes a model and returns the bytes written.
fn publish(dir: &Path, model: &str, key_file: &str, state: &str) -> Vec<u8> {
	let site = dir.join("site");
	let output = stack(&[
		"publish",
		model,
		"--generation",
		"g1",
		"--out",
		site.to_str().unwrap(),
		"--signing-key-file",
		key_file,
		"--state",
		state,
	]);
	assert!(output.status.success(), "{}", stderr(&output));
	fs::read(site.join(".well-known/trinity-stack.json")).unwrap()
}

/// Serves `document` to one request on a loopback port and returns its URL.
fn serve_once(document: Vec<u8>) -> String {
	respond_once("200 OK", "", document)
}

/// Answers one request with `status`, extra `headers` and `body`, and returns the URL.
fn respond_once(status: &'static str, headers: &'static str, body: Vec<u8>) -> String {
	let length = format!("Content-Length: {}\r\n", body.len());
	respond_with_head(format!("HTTP/1.1 {status}\r\n{headers}{length}"), body)
}

/// Answers one request with `head` and `body`, closing the connection to end the body.
fn respond_with_head(head: String, body: Vec<u8>) -> String {
	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	let url = format!("http://{}/stack.json", listener.local_addr().unwrap());
	thread::spawn(move || {
		let (mut socket, _) = listener.accept().unwrap();
		let mut request = [0; 4096];
		let _ = socket.read(&mut request);
		socket.write_all(format!("{head}Connection: close\r\n\r\n").as_bytes()).unwrap();
		let _ = socket.write_all(&body);
	});
	url
}

#[test]
fn a_redirect_is_refused_and_says_where_it_led() {
	let url =
		respond_once("301 Moved Permanently", "Location: http://elsewhere.example/\r\n", vec![]);
	let output = stack(&["verify", &url]);
	assert!(!output.status.success());
	assert!(stderr(&output).contains("redirects are not followed"), "{}", stderr(&output));
	assert!(stderr(&output).contains("http://elsewhere.example/"), "{}", stderr(&output));
}

#[test]
fn publish_checks_the_url_before_writing_anything() {
	let dir = tempfile::tempdir().unwrap();
	let model = write_model(dir.path(), "Local", None);
	let site = dir.path().join("site");
	let output = stack(&[
		"publish",
		&model,
		"--generation",
		"g1",
		"--out",
		site.to_str().unwrap(),
		"--url",
		"http://stack.example/s.json",
	]);
	assert!(stderr(&output).contains("invalid-url"), "{}", stderr(&output));
	assert!(!site.exists(), "nothing is published when the link would be refused");
}

#[test]
fn verify_fails_on_an_expired_stack_but_still_prints_it() {
	let dir = tempfile::tempdir().unwrap();
	let model = write_model(dir.path(), "Gone", Some(LONG_AGO));
	let site = dir.path().join("site");
	let published =
		stack(&["publish", &model, "--generation", "g1", "--out", site.to_str().unwrap()]);
	assert!(published.status.success(), "{}", stderr(&published));
	let output = stack(&["verify", site.join(".well-known/trinity-stack.json").to_str().unwrap()]);
	assert!(!output.status.success());
	let report: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
	assert_eq!(report["expired"], true);
}

#[test]
fn a_published_stack_opens_under_the_printed_key_only() {
	let dir = tempfile::tempdir().unwrap();
	let key_file = dir.path().join("key");
	let keygen = stack(&["keygen", "--out", key_file.to_str().unwrap()]);
	assert!(keygen.status.success(), "{}", stderr(&keygen));
	let key = stdout(&keygen).trim().to_owned();

	let model = write_model(dir.path(), "Local", None);
	let state = dir.path().join("state.json");
	publish(dir.path(), &model, key_file.to_str().unwrap(), state.to_str().unwrap());
	let served = dir.path().join("site/.well-known/trinity-stack.json");
	let served = served.to_str().unwrap();

	let verified = stack(&["verify", served, "--key", &key]);
	assert!(verified.status.success(), "{}", stderr(&verified));
	let report: serde_json::Value = serde_json::from_str(&stdout(&verified)).unwrap();
	assert_eq!((report["signed"].clone(), report["expired"].clone()), (true.into(), false.into()));

	let other = stack(&["keygen", "--out", dir.path().join("other").to_str().unwrap()]);
	let wrong = stack(&["verify", served, "--key", stdout(&other).trim()]);
	assert!(!wrong.status.success());
	assert!(stderr(&wrong).contains("bad-signature"), "{}", stderr(&wrong));

	let unchecked: serde_json::Value =
		serde_json::from_str(&stdout(&stack(&["verify", served]))).unwrap();
	assert_eq!(unchecked["signed"], false, "without a key nothing checks the signature");
	assert_eq!(unchecked["envelope"], true, "but the file still says it carries one");
}

#[test]
fn a_descriptor_past_the_size_cap_is_unreachable() {
	let too_large = vec![b' '; 1024 * 1024 + 1];
	let declared = respond_once("200 OK", "", too_large.clone());
	let streamed = respond_with_head("HTTP/1.1 200 OK\r\n".into(), too_large);
	for url in [declared, streamed] {
		let output = stack(&["verify", &url]);
		assert!(!output.status.success());
		assert!(stderr(&output).contains("larger than"), "{}", stderr(&output));
	}
}

#[cfg(unix)]
#[test]
fn a_published_descriptor_is_readable_by_the_web_server() {
	use std::os::unix::fs::PermissionsExt;
	let dir = tempfile::tempdir().unwrap();
	let model = write_model(dir.path(), "Local", None);
	let site = dir.path().join("site");
	let output = stack(&["publish", &model, "--generation", "g1", "--out", site.to_str().unwrap()]);
	assert!(output.status.success(), "{}", stderr(&output));
	let served = fs::metadata(site.join(".well-known/trinity-stack.json")).unwrap();
	assert_ne!(served.permissions().mode() & 0o004, 0, "a web server as another user reads it");
}

#[test]
fn keygen_creates_the_directory_it_writes_into() {
	let dir = tempfile::tempdir().unwrap();
	let key = dir.path().join("fresh/stack.key");
	let output = stack(&["keygen", "--out", key.to_str().unwrap()]);
	assert!(output.status.success(), "{}", stderr(&output));
	assert!(key.exists());
}

#[test]
fn bundle_refuses_an_expired_stack_and_never_lowers_sequence() {
	let dir = tempfile::tempdir().unwrap();
	let key_file = dir.path().join("key");
	let key = stdout(&stack(&["keygen", "--out", key_file.to_str().unwrap()]))
		.trim()
		.to_owned();
	let key_file = key_file.to_str().unwrap();
	let state = dir.path().join("state.json");
	let state = state.to_str().unwrap();
	let older = publish(dir.path(), &write_model(dir.path(), "Older", None), key_file, state);
	let newer = publish(dir.path(), &write_model(dir.path(), "Newer", None), key_file, state);
	let expired =
		publish(dir.path(), &write_model(dir.path(), "Expired", Some(LONG_AGO)), key_file, state);
	let out = dir.path().join("bundled.json");
	let out = out.to_str().unwrap();

	let first = stack(&["bundle", &serve_once(newer.clone()), "--key", &key, "--out", out]);
	assert!(first.status.success(), "{}", stderr(&first));

	let rollback = stack(&["bundle", &serve_once(older), "--key", &key, "--out", out]);
	assert!(!rollback.status.success());
	assert!(stderr(&rollback).contains("rollback"), "{}", stderr(&rollback));

	let gone = stack(&["bundle", &serve_once(expired), "--key", &key, "--out", out]);
	assert!(!gone.status.success());
	assert!(stderr(&gone).contains("past expiresAt"), "{}", stderr(&gone));

	assert_eq!(fs::read(out).unwrap(), newer, "the bundled copy is still the newer one");
}

/// A build that does not allow reserved values may ship an unsigned stack, such as a local
/// previewnet-engine network, so `bundle` writes the copy a URL without a key serves.
#[test]
fn bundle_writes_an_unsigned_stack() {
	let dir = tempfile::tempdir().unwrap();
	let model = write_model(dir.path(), "Local", None);
	let site = dir.path().join("site");
	let published =
		stack(&["publish", &model, "--generation", "g1", "--out", site.to_str().unwrap()]);
	assert!(published.status.success(), "{}", stderr(&published));
	let served = fs::read(site.join(".well-known/trinity-stack.json")).unwrap();
	let out = dir.path().join("bundled.json");

	let output = stack(&["bundle", &serve_once(served.clone()), "--out", out.to_str().unwrap()]);

	assert!(output.status.success(), "{}", stderr(&output));
	assert_eq!(fs::read(&out).unwrap(), served);
}

/// A publisher runs `stack verify --config` on its own config before a build, from wherever its
/// pipeline runs, so the copy is read from beside the config. A copy past `expiresAt` fails as
/// `verify` fails on one, since the build would ship it.
#[test]
fn verify_config_reads_the_copy_beside_the_config() {
	let dir = tempfile::tempdir().unwrap();
	let key_file = dir.path().join("key");
	let key = stdout(&stack(&["keygen", "--out", key_file.to_str().unwrap()]))
		.trim()
		.to_owned();
	let key_file = key_file.to_str().unwrap();
	let state = dir.path().join("state.json");
	let state = state.to_str().unwrap();
	let link = format!("polkadotapp://stack?key={key}&url=https%3A%2F%2Fstack.example%2Fs.json");
	let config = dir.path().join("production.build.json");
	let written = serde_json::json!({
		"$v": 1, "name": "local", "link": link, "reservedValues": { "allowed": false },
	});
	fs::write(&config, written.to_string()).unwrap();
	let copy = dir.path().join("local.json");
	let verify_with_copy = |document: Vec<u8>| {
		fs::write(&copy, document).unwrap();
		let output = stack(&["verify", "--config", config.to_str().unwrap()]);
		let report: serde_json::Value = serde_json::from_str(&stdout(&output))
			.unwrap_or_else(|_| panic!("no report: {}", stderr(&output)));
		(output.status.success(), report["signed"].clone(), report["expired"].clone())
	};

	let current = publish(dir.path(), &write_model(dir.path(), "Current", None), key_file, state);
	let expired =
		publish(dir.path(), &write_model(dir.path(), "Expired", Some(LONG_AGO)), key_file, state);

	assert_eq!(
		[verify_with_copy(current), verify_with_copy(expired)],
		[(true, true.into(), false.into()), (false, true.into(), true.into()),]
	);
}

/// A pipeline stops a build on the exit code, and whoever reads its log has to see which file to
/// write again. Facts passed with a stack in place of a config are refused too, since they would
/// go unchecked.
#[test]
fn verify_config_refuses_a_file_that_is_not_the_stacks_chain_facts() {
	let stacks = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../stacks");
	let config = stacks.join("nightly.build.json");
	let facts = stacks.join("chain-facts/previewnet.json");
	let (config, facts) = (config.to_str().unwrap(), facts.to_str().unwrap());

	let [another_stacks, no_facts] = [facts, config].map(|file| {
		let output = stack(&["verify", "--config", config, "--chain-facts", file]);
		assert!(!output.status.success(), "a build must not ship {file} with this config");
		stderr(&output)
	});

	assert!(
		[facts, "paseo-next-v2.json", "the chain facts are another stack's"]
			.iter()
			.all(|part| another_stacks.contains(part)),
		"the log has to name both files and say what is wrong: {another_stacks}"
	);
	assert!(
		no_facts.contains(&format!("{config} is not a file `stack chain-facts` writes")),
		"the log has to name the file to write again: {no_facts}"
	);
	let copy = stacks.join("previewnet.json");
	let without_config = stack(&["verify", copy.to_str().unwrap(), "--chain-facts", facts]);
	assert_eq!(without_config.status.code(), Some(2), "{}", stderr(&without_config));
}

/// With `--skip-same-projection`, a bundled copy changes only when a field truapi-host reads or a
/// build pins, the generation or the validity window does, so a republish that raises only
/// `sequence` leaves it in place. Without it, other hosts' build steps get every accepted copy,
/// since they read fields truapi-host does not.
#[test]
fn test_bundle_skip_same_projection() {
	let dir = tempfile::tempdir().unwrap();
	let key_file = dir.path().join("key");
	let key = stdout(&stack(&["keygen", "--out", key_file.to_str().unwrap()]))
		.trim()
		.to_owned();
	let key_file = key_file.to_str().unwrap();
	let state = dir.path().join("state.json");
	let state = state.to_str().unwrap();
	let out = dir.path().join("bundled.json");
	let out = out.to_str().unwrap();
	let bundle = |document: Vec<u8>, flags: &[&str]| {
		let url = serve_once(document);
		let mut args = vec!["bundle", url.as_str(), "--key", &key, "--out", out];
		args.extend_from_slice(flags);
		stack(&args)
	};
	let skip = ["--skip-same-projection"];

	let first = publish(dir.path(), &write_model(dir.path(), "First", None), key_file, state);
	assert!(bundle(first.clone(), &skip).status.success());

	let rename = publish(dir.path(), &write_model(dir.path(), "Rename", None), key_file, state);
	let rename_output = bundle(rename, &skip);
	assert!(rename_output.status.success());
	assert!(stdout(&rename_output).contains("is current"));
	assert_eq!(fs::read(out).unwrap(), first);

	let far_future = Some(4_000_000_000);
	let expiry_model = write_model(dir.path(), "Expiry", far_future);
	let expiry = publish(dir.path(), &expiry_model, key_file, state);
	assert!(bundle(expiry.clone(), &skip).status.success());
	assert_eq!(fs::read(out).unwrap(), expiry);

	let generic_model = write_model(dir.path(), "Generic", far_future);
	let generic = publish(dir.path(), &generic_model, key_file, state);
	assert!(bundle(generic.clone(), &[]).status.success());
	assert_eq!(fs::read(out).unwrap(), generic);

	let site = dir.path().join("restart");
	let restart_output = stack(&[
		"publish",
		&write_model(dir.path(), "Restart", None),
		"--generation",
		"g2",
		"--out",
		site.to_str().unwrap(),
		"--signing-key-file",
		key_file,
		"--state",
		state,
	]);
	assert!(restart_output.status.success());
	let new_generation = fs::read(site.join(".well-known/trinity-stack.json")).unwrap();
	assert!(bundle(new_generation.clone(), &skip).status.success());
	assert_eq!(fs::read(out).unwrap(), new_generation);

	let fallback_model = write_model(dir.path(), "Fallback", None);
	let mut fallback_json: serde_json::Value =
		serde_json::from_slice(&fs::read(&fallback_model).unwrap()).unwrap();
	fallback_json["chains"][1]["rpc"]
		.as_array_mut()
		.unwrap()
		.push("ws://127.0.0.1:9945".into());
	fs::write(&fallback_model, fallback_json.to_string()).unwrap();
	let fallback_site = dir.path().join("fallback");
	let fallback_output = stack(&[
		"publish",
		&fallback_model,
		"--generation",
		"g2",
		"--out",
		fallback_site.to_str().unwrap(),
		"--signing-key-file",
		key_file,
		"--state",
		state,
	]);
	assert!(fallback_output.status.success());
	let fallback = fs::read(fallback_site.join(".well-known/trinity-stack.json")).unwrap();
	assert!(bundle(fallback.clone(), &skip).status.success());
	assert_eq!(fs::read(out).unwrap(), fallback);
}

/// Every account derives under the TLD and is stored under the id, so `bundle` rejects a copy that
/// changes either, also when the existing copy was signed with another key or cannot be read at
/// all.
#[test]
fn test_bundle_tld_pin() {
	let dir = tempfile::tempdir().unwrap();
	let keygen = |file: &str| {
		let path = dir.path().join(file);
		let key = stdout(&stack(&["keygen", "--out", path.to_str().unwrap()])).trim().to_owned();
		(key, path.to_str().unwrap().to_owned())
	};
	let (key, key_file) = keygen("key");
	let (_, other_key_file) = keygen("other-key");
	let state = dir.path().join("state.json");
	let state = state.to_str().unwrap();
	let out = dir.path().join("bundled.json");
	let out = out.to_str().unwrap();
	let bundle =
		|document: Vec<u8>| stack(&["bundle", &serve_once(document), "--key", &key, "--out", out]);
	let other_tld_model = |name: &str| {
		let path = write_model(dir.path(), name, None);
		let mut model: serde_json::Value =
			serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
		model["tld"] = "other".into();
		fs::write(&path, model.to_string()).unwrap();
		path
	};

	let first = publish(dir.path(), &write_model(dir.path(), "First", None), &key_file, state);
	assert!(bundle(first.clone()).status.success());
	let tld_change = publish(dir.path(), &other_tld_model("Move"), &key_file, state);
	let tld_change_output = bundle(tld_change.clone());
	assert!(!tld_change_output.status.success());
	assert!(stderr(&tld_change_output).contains("changes every account"));
	assert!(stderr(&tld_change_output).contains(out));
	assert_eq!(fs::read(out).unwrap(), first);

	let renamed_model = write_model(dir.path(), "Renamed", None);
	let mut renamed: serde_json::Value =
		serde_json::from_slice(&fs::read(&renamed_model).unwrap()).unwrap();
	renamed["id"] = "renamed".into();
	fs::write(&renamed_model, renamed.to_string()).unwrap();
	let id_change_output = bundle(publish(dir.path(), &renamed_model, &key_file, state));
	assert!(!id_change_output.status.success());
	assert!(stderr(&id_change_output).contains("changes the id from local to renamed"));
	assert_eq!(fs::read(out).unwrap(), first);

	let other_state = dir.path().join("other-state.json");
	let rotation = publish(
		dir.path(),
		&other_tld_model("Rotation"),
		&other_key_file,
		other_state.to_str().unwrap(),
	);
	fs::write(out, &rotation).unwrap();
	let next = publish(dir.path(), &write_model(dir.path(), "Next", None), &key_file, state);
	let rotation_output = bundle(next);
	assert!(!rotation_output.status.success());
	assert!(stderr(&rotation_output).contains("changes every account"));
	assert_eq!(fs::read(out).unwrap(), rotation);

	fs::write(out, b"not json").unwrap();
	let unreadable_output = bundle(tld_change);
	assert!(!unreadable_output.status.success());
	assert!(stderr(&unreadable_output).contains("cannot read the tld"));
	assert!(stderr(&unreadable_output).contains("on purpose"));
	assert_eq!(fs::read(out).unwrap(), b"not json");
}

/// Runs `truapi-host --stack <stack> network-check [args]` with no routing variable inherited.
fn network_check(stack: &str, args: &[&str]) -> Output {
	let mut command = vec!["--stack", stack, "network-check"];
	command.extend_from_slice(args);
	host_with_env(&command, &[])
}

/// A plain descriptor whose roles all point at loopback ports nothing listens on.
fn local_descriptor(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
	let genesis = |byte: &str| format!("0x{}", byte.repeat(32));
	let mut descriptor = serde_json::json!({
		"$v": 1, "sequence": 1, "generation": "g1",
		"id": "staging-fork", "name": "Staging", "network": "staging", "tld": "paseo",
		"services": [{ "kind": "dub", "urls": ["https://dub.example/"] }],
		"dotns": { "popController": format!("0x{}", "ab".repeat(20)) },
		"chains": [
			{ "role": "Relay", "genesisHash": genesis("01"), "rpc": ["ws://127.0.0.1:1"] },
			{ "role": "People", "genesisHash": genesis("02"), "paraId": 1004, "rpc": ["ws://127.0.0.1:2"] },
			{ "role": "AssetHub", "genesisHash": genesis("03"), "paraId": 1000, "rpc": ["ws://127.0.0.1:3"] },
			{ "role": "Bulletin", "genesisHash": genesis("04"), "paraId": 1010, "rpc": ["ws://127.0.0.1:4"] },
		],
	});
	edit(&mut descriptor);
	descriptor.to_string().into_bytes()
}

fn write_descriptor(dir: &Path, descriptor: &[u8]) -> String {
	let path = dir.join("stack.json");
	fs::write(&path, descriptor).unwrap();
	path.to_str().unwrap().to_owned()
}

/// A local stack resolves from the file alone: exit 0 without any node on the loopback ports
/// shows no chain was contacted. Its state directory is named from the file's path, the id of a
/// local stack, and not from the `id` its descriptor declares.
#[test]
fn test_network_check_local_stack() {
	let dir = tempfile::tempdir().unwrap();
	let file = write_descriptor(dir.path(), &local_descriptor(|_| {}));
	let output = network_check(&file, &[]);
	assert!(output.status.success());
	let report: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
	let genesis = |byte: &str| format!("0x{}", byte.repeat(32));
	let stack_id = format!("file:{}", fs::canonicalize(&file).unwrap().display());
	let tag = hex::encode(&Sha256::digest(stack_id)[..16]);
	assert_eq!(
		report,
		serde_json::json!({
			"schema_version": 1,
			"network": "staging",
			"state_directory": format!("stack-{tag}"),
			"namespace": "paseo",
			"identity_backend_base": "https://dub.example/api/v1",
			"people": { "ws": "ws://127.0.0.1:2", "genesis": genesis("02") },
			"asset_hub": { "ws": "ws://127.0.0.1:3", "genesis": genesis("03") },
			"bulletin": { "ws": "ws://127.0.0.1:4", "genesis": genesis("04") },
		})
	);
}

/// A host keeps its state under the name `network-check` prints and nowhere else, so not under
/// the descriptor's namespace, which a fork has in common with its source. The pairing host
/// stops at a script that does not exist, after it has opened its storage.
#[test]
fn test_pairing_host_state_directory() {
	let dir = tempfile::tempdir().unwrap();
	let file = write_descriptor(dir.path(), &local_descriptor(|_| {}));
	let report: serde_json::Value =
		serde_json::from_str(&stdout(&network_check(&file, &[]))).unwrap();
	let base = dir.path().join("base");
	let script = dir.path().join("no-such-script.ts");
	let pairing_host = ["pairing-host", "--frame-listen", "127.0.0.1:0", "--base-path"];
	let mut command = vec!["--stack", &file];
	command.extend(pairing_host);
	command.extend([base.to_str().unwrap(), "--script", script.to_str().unwrap()]);
	let output = host_with_env(&command, &[]);

	let stored: Vec<_> = fs::read_dir(base.join("v2"))
		.into_iter()
		.flatten()
		.map(|entry| entry.unwrap().file_name().into_string().unwrap())
		.collect();
	assert_eq!(stored, [report["state_directory"].as_str().unwrap()], "{}", stderr(&output));
}

#[test]
fn test_network_check_url_and_link() {
	let plain = local_descriptor(|_| {});
	let served = network_check(&serve_once(plain.clone()), &[]);
	assert!(served.status.success());

	let secret = [7; 32];
	let signed = trinity_stack::sign(&plain, &secret).unwrap();
	let link_with = |secret: &[u8; 32], url: &str| {
		let key = format!("0x{}", hex::encode(trinity_stack::public_key(secret)));
		trinity_stack::Pointer::new(url, Some(&key))
			.unwrap()
			.to_link(trinity_stack::DEFAULT_LINK_BASE)
	};
	let linked = network_check(&link_with(&secret, &serve_once(signed.clone())), &[]);
	assert!(linked.status.success());

	let wrong_key = network_check(&link_with(&[9; 32], &serve_once(signed)), &[]);
	assert!(!wrong_key.status.success());
	assert!(stderr(&wrong_key).contains("bad-signature"));
}

/// A stack never runs under the `polkadot` namespace, so that the CLI presents none as Polkadot.
/// A Polkadot fork on the `dot` TLD and Polkadot's genesis runs only with `--allow-reserved-values`
/// or `HOST_CLI_ALLOW_RESERVED_VALUES`, which the error names, and then resolves under its own
/// namespace: whether its chains are Polkadot itself is checked against the chains before a
/// command runs, which `network-check` does not contact.
#[test]
fn test_network_check_polkadot_values() {
	let dir = tempfile::tempdir().unwrap();
	let polkadot = local_descriptor(|descriptor| descriptor["id"] = "polkadot".into());
	let output = network_check(&write_descriptor(dir.path(), &polkadot), &[]);
	assert!(stderr(&output).contains("the polkadot namespace"));

	let polkadot_fork = local_descriptor(|descriptor| {
		descriptor["id"] = "polkadot-fork".into();
		descriptor["tld"] = "dot".into();
		descriptor["chains"][1]["genesisHash"] =
			"0x67fa177a097bfa18f77ea95ab56e9bcdfeb0e5b8a40e46298bb93e16b6fc5008".into();
	});
	let fork_file = write_descriptor(dir.path(), &polkadot_fork);
	let refused = network_check(&fork_file, &[]);
	assert!(
		stderr(&refused).contains("pass --allow-reserved-values"),
		"the refusal names the flag that lets the fork run"
	);
	let output = network_check(&fork_file, &["--allow-reserved-values"]);
	let routing: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
	assert_eq!(routing["network"], "polkadot-fork");
	let with_env = |value| {
		host_with_env(
			&["--stack", &fork_file, "network-check"],
			&[("HOST_CLI_ALLOW_RESERVED_VALUES", value)],
		)
	};
	let from_env = with_env("1");
	assert!(from_env.status.success(), "{}", stderr(&from_env));
	assert!(
		stderr(&with_env("0")).contains("pass --allow-reserved-values"),
		"`0` leaves the flag unset, so the fork is refused"
	);
}

/// `--network` picks a built-in network and a stack any other one, and the error names where
/// the stack came from, whichever side of the subcommand the flags are on.
#[test]
fn test_network_and_stack_conflict() {
	let dir = tempfile::tempdir().unwrap();
	let file = write_descriptor(dir.path(), &local_descriptor(|_| {}));
	let assert_conflict = |args: &[&str], env: &[(&str, &str)], source: &str| {
		let output = host_with_env(args, env);
		assert!(!output.status.success());
		let message = stderr(&output);
		assert!(message.contains("--network cannot be used with") && message.contains(source));
	};
	assert_conflict(
		&["--network", "previewnet", "--stack", &file, "network-check"],
		&[],
		"--stack",
	);
	assert_conflict(
		&["network-check", "--network", "previewnet", "--stack", &file],
		&[],
		"--stack",
	);
	assert_conflict(
		&["--network", "previewnet", "network-check", "--stack", &file],
		&[],
		"--stack",
	);
	assert_conflict(
		&["network-check", "--network", "previewnet"],
		&[("HOST_CLI_STACK", &file)],
		"HOST_CLI_STACK",
	);
}

#[test]
fn test_network_check_light_client_stack() {
	let dir = tempfile::tempdir().unwrap();
	let file = write_descriptor(dir.path(), &local_descriptor(|_| {}));
	let output = network_check(&file, &["--chain-backend", "light-client"]);
	assert!(!output.status.success());
	assert!(stderr(&output).contains("--stack"));
}

/// An exported but empty `HOST_CLI_STACK` is unset, so `--network` selects the built-in network
/// as it is.
#[test]
fn test_blank_stack_variable() {
	let output =
		host_with_env(&["network-check", "--network", "previewnet"], &[("HOST_CLI_STACK", "")]);
	assert!(output.status.success());
	let report: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
	assert_eq!(report["network"], "previewnet");
	assert!(!report["people"]["ws"].as_str().unwrap().starts_with("ws://127.0.0.1"));
}

/// Runs `truapi-host <args>` with `env` set and no `HOST_CLI_STACK` inherited.
///
/// Its state goes to a directory of its own, since commands without
/// `--base-path` keep a stack's descriptor under the user's state directory.
fn host_with_env(args: &[&str], env: &[(&str, &str)]) -> Output {
	let state = tempfile::tempdir().expect("temporary directory");
	let mut command = Command::new(env!("CARGO_BIN_EXE_truapi-host"));
	command
		.args(args)
		.env("TRUAPI_HOST_NO_UPDATE", "1")
		.env("XDG_STATE_HOME", state.path())
		.env_remove("HOST_CLI_STACK")
		.env_remove("HOST_CLI_ALLOW_RESERVED_VALUES");
	command.envs(env.iter().copied()).output().expect("truapi-host did not start")
}
