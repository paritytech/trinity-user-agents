//! `truapi-host stack`: publish, check and bundle Trinity stack descriptors with the
//! `trinity-stack` crate, the same rules the host core runs.

use std::{
	collections::BTreeMap,
	fs,
	io::{IsTerminal, Write},
	ops::ControlFlow,
	path::{Path, PathBuf},
	sync::Arc,
	time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Subcommand;
use crossterm::style::Stylize;
use tokio::runtime::Handle;
use trinity_stack::{
	DEFAULT_LINK_BASE, Descriptor, Document, Fetched, Pointer, PublishState, Rendered, Status,
	accept, open, render,
};
use truapi::{
	Spawner,
	platform::{BuildConfig, BundledChainFacts, ChainFactsReadError, StackServices},
	time::{self, Backoff},
};
use truapi_provider::{ChainSource, EmbeddedChainProvider};
use zeroize::Zeroizing;

use crate::{
	build_config,
	file_access::{self, FileAccess},
	network::ensure_built_in_runnable,
	stack_descriptor::{
		FETCH_TIMEOUT, bundles_same, describe_pin_change, fetch, light_client_chains, pointer_of,
		read_stack, refused, unix_now,
	},
	terminal_ui::qr_rows,
};

/// Where `publish` writes the descriptor under its output directory.
const WELL_KNOWN: &str = ".well-known/trinity-stack.json";

#[derive(Subcommand)]
pub enum StackCommand {
	/// Write a new signing key to a file and print its public key.
	Keygen {
		/// File to create; refused if it exists. Readable by its owner only.
		#[arg(long)]
		out: PathBuf,
	},
	/// Render a model, check it, sign it when given a key, and write
	/// `<out>/.well-known/trinity-stack.json` for a static host.
	Publish {
		/// A descriptor without `$v`, `sequence` and `generation`.
		model: PathBuf,
		/// The stack's current generation, changed whenever its chains restart.
		#[arg(long)]
		generation: String,
		/// Directory to write under.
		#[arg(long)]
		out: PathBuf,
		/// File holding the 0x-prefixed secret key, as `keygen` writes it.
		#[arg(long)]
		signing_key_file: Option<PathBuf>,
		/// File that keeps `sequence` between publishes. Keep it outside anything
		/// a wipe deletes.
		#[arg(long)]
		state: Option<PathBuf>,
		/// Where the descriptor will be served, to print its link.
		#[arg(long)]
		url: Option<String>,
	},
	/// Check a descriptor and print it with whether it is signed, stale or expired.
	///
	/// Exits non-zero when the descriptor breaks a rule or the stack is past `expiresAt`, so a
	/// monitoring job can rely on the exit code. A stale copy is reported, not failed.
	Verify {
		/// A link, a URL or a local file.
		#[arg(required_unless_present = "config")]
		stack: Option<String>,
		/// The public key the descriptor must be signed with.
		#[arg(long, conflicts_with = "config")]
		key: Option<String>,
		/// A host build config to check, with the descriptor copy it names in the same
		/// directory, in place of a stack. Also exits non-zero when the core would refuse
		/// the copy under the config, and reads no network.
		#[arg(long, conflicts_with = "stack")]
		config: Option<PathBuf>,
		/// The chain facts file the build ships beside that copy, as `chain-facts`
		/// writes it. Also exits non-zero when it was written for another stack or
		/// another payment asset.
		#[arg(long, requires = "config", conflicts_with = "stack")]
		chain_facts: Option<PathBuf>,
	},
	/// Fetch and verify a stack, and write the copy a host build ships.
	///
	/// The previous copy at `--out` counts as stored: it pins the `tld`, and a
	/// rebundle of a signed stack never lowers `sequence`. Refuses an expired
	/// copy.
	Bundle {
		/// A link or a URL.
		stack: String,
		/// The public key the descriptor must be signed with.
		#[arg(long)]
		key: Option<String>,
		/// File to write the bundled copy to.
		#[arg(long)]
		out: PathBuf,
		/// Leave `--out` untouched when the fetched copy differs from it only in
		/// fields truapi-host does not read and the core does not pin.
		#[arg(long)]
		skip_same_projection: bool,
		/// Also fetch and check the light specs of the relay, People, Asset Hub
		/// and Bulletin, and write them to this file by their `sha256`, for the
		/// light client to start from without their servers.
		#[arg(long)]
		light_specs: Option<PathBuf>,
	},
	/// Read what a stack's chains say of themselves, and write the file a host
	/// build ships beside its copy of the stack.
	///
	/// An app takes each chain's address prefix only from this file. It uses
	/// the native tokens and payment asset in it until it has read the chains.
	/// Leaves `--out` untouched when a chain cannot be read over its RPC nodes.
	ChainFacts {
		/// The host build config, with the descriptor copy it names in the same
		/// directory.
		#[arg(long)]
		config: PathBuf,
		/// File to write the facts to.
		#[arg(long)]
		out: PathBuf,
	},
	/// Print the link that carries a pointer, and its QR code.
	Link {
		/// The descriptor's URL.
		url: String,
		/// The stack's public key, when it is signed.
		#[arg(long)]
		key: Option<String>,
	},
}

/// Run one `stack` subcommand.
pub async fn run(command: StackCommand) -> Result<()> {
	match command {
		StackCommand::Keygen { out } => keygen(&out),
		StackCommand::Publish { model, generation, out, signing_key_file, state, url } => {
			let secret = signing_key_file.as_deref().map(read_secret).transpose()?;
			let secret = secret.as_deref();
			publish(&model, &generation, &out, secret, state.as_deref(), url.as_deref())
		},
		StackCommand::Verify { config: Some(config), chain_facts, .. } => {
			verify_config(&config, chain_facts.as_deref())
		},
		StackCommand::Verify { stack: Some(stack), key, config: None, .. } => {
			verify(&stack, key.as_deref()).await
		},
		StackCommand::Verify { stack: None, config: None, .. } => {
			unreachable!("clap requires a stack or --config")
		},
		StackCommand::Bundle { stack, key, out, skip_same_projection, light_specs } => {
			bundle(&stack, key.as_deref(), &out, skip_same_projection, light_specs.as_deref()).await
		},
		StackCommand::ChainFacts { config, out } => write_chain_facts(&config, &out).await,
		StackCommand::Link { url, key } => {
			let link =
				Pointer::new(&url, key.as_deref()).map_err(refused)?.to_link(DEFAULT_LINK_BASE);
			println!("{link}");
			let terminal = std::io::stdout().is_terminal();
			for row in qr_rows(&link).context("link does not fit in a QR code")? {
				match terminal {
					true => println!("{}", row.black().on_white()),
					false => println!("{row}"),
				}
			}
			Ok(())
		},
	}
}

fn keygen(out: &Path) -> Result<()> {
	let mut secret = Zeroizing::new([0u8; 32]);
	getrandom::getrandom(secret.as_mut()).map_err(|error| anyhow!("no randomness: {error}"))?;
	if let Some(parent) = out.parent().filter(|parent| !parent.is_empty()) {
		fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
	}
	let mut options = fs::OpenOptions::new();
	options.write(true).create_new(true);
	#[cfg(unix)]
	std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
	let mut file = options.open(out).with_context(|| format!("create {}", out.display()))?;
	let encoded = Zeroizing::new(format!("0x{}\n", hex::encode(secret.as_ref())));
	file.write_all(encoded.as_bytes())?;
	println!("0x{}", hex::encode(trinity_stack::public_key(&secret)));
	Ok(())
}

fn read_secret(path: &Path) -> Result<Zeroizing<[u8; 32]>> {
	let text = Zeroizing::new(
		fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?,
	);
	let digits = text.trim().strip_prefix("0x").unwrap_or(text.trim());
	let mut secret = Zeroizing::new([0u8; 32]);
	hex::decode_to_slice(digits, secret.as_mut())
		.with_context(|| format!("{} is not a 32-byte hex secret key", path.display()))?;
	Ok(secret)
}

fn publish(
	model: &Path,
	generation: &str,
	out: &Path,
	secret: Option<&[u8; 32]>,
	state_file: Option<&Path>,
	url: Option<&str>,
) -> Result<()> {
	let link = url
		.map(|url| {
			let key = secret
				.map(|secret| format!("0x{}", hex::encode(trinity_stack::public_key(secret))));
			Pointer::new(url, key.as_deref()).map(|pointer| pointer.to_link(DEFAULT_LINK_BASE))
		})
		.transpose()
		.map_err(refused)?;
	let model = fs::read(model).with_context(|| format!("read {}", model.display()))?;
	let previous = match state_file {
		Some(path) if path.exists() => {
			let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
			Some(
				serde_json::from_slice::<PublishState>(&bytes)
					.with_context(|| format!("{} is not a publish state", path.display()))?,
			)
		},
		_ => None,
	};
	let Rendered { plain, state } =
		render(&model, generation, previous.as_ref(), unix_now()).map_err(refused)?;
	let document = match secret {
		Some(secret) => trinity_stack::sign(&plain, secret).map_err(refused)?,
		None => plain,
	};
	let path = out.join(WELL_KNOWN);
	// The state goes first: if the descriptor write then fails, a retry repeats the same
	// `sequence` rather than skipping one the readers never saw.
	if let Some(state_file) = state_file {
		let encoded = serde_json::to_vec_pretty(&state)?;
		file_access::write_atomically(state_file, &encoded, FileAccess::Shared)?;
	}
	file_access::write_atomically(&path, &document, FileAccess::Shared)?;
	println!("wrote {}, sequence {}", path.display(), state.sequence);
	if let Some(link) = link {
		println!("{link}");
	}
	Ok(())
}

async fn verify(stack: &str, key: Option<&str>) -> Result<()> {
	let (pointer, bytes) = read_stack(stack, key).await?;
	print_report(stack, &pointer, &bytes)
}

/// Checks the build config at `path` with its descriptor copy and the file at `chain_facts`, if
/// any, then prints the copy as [`verify`] prints a stack.
fn verify_config(path: &Path, chain_facts: Option<&Path>) -> Result<()> {
	let config = build_config::read(path)?;
	let (copy_path, copy) = read_copy(path, &config)?;
	build_config::check(&config, &copy)?;
	if let Some(facts_path) = chain_facts {
		let file =
			fs::read(facts_path).with_context(|| format!("read {}", facts_path.display()))?;
		let facts = BundledChainFacts::parse(&file).with_context(|| {
			format!("{} is not a file `stack chain-facts` writes", facts_path.display())
		})?;
		build_config::check_chain_facts(&config, &copy, &facts)
			.with_context(|| format!("check {}", facts_path.display()))?;
	}
	print_report(&copy_path.display().to_string(), config.pointer(), &copy)
}

/// The path and bytes of the descriptor copy that `config`, the build config at `path`, names.
fn read_copy(path: &Path, config: &BuildConfig) -> Result<(PathBuf, Vec<u8>)> {
	let copy_path = path.with_file_name(config.descriptor_file_name());
	let copy = fs::read(&copy_path).with_context(|| format!("read {}", copy_path.display()))?;
	Ok((copy_path, copy))
}

/// Writes to `out` what the chains of the stack the build config at `path` names say of
/// themselves.
async fn write_chain_facts(path: &Path, out: &Path) -> Result<()> {
	let config = build_config::read(path)?;
	let (_, copy) = read_copy(path, &config)?;
	let services = build_config::launch_services(&config, &copy)?;
	let facts = read_chain_facts(&config.pointer().stack_id(), &services)
		.await
		.map_err(|error| anyhow!("{error:#}, so {} is unchanged", out.display()))?;
	file_access::write_atomically(out, facts.to_file().as_bytes(), FileAccess::Shared)?;
	println!("wrote {}, {} chains", out.display(), services.chains.len());
	Ok(())
}

/// What the chains of `services`, those of the stack `stack_id`, say of themselves, read over
/// their RPC nodes.
///
/// Tries up to three times, each time over every chain's next node, since a public node can be
/// down. It pauses in between, because a chain can have a single node, and stops at once when
/// trying again cannot help.
async fn read_chain_facts(stack_id: &str, services: &StackServices) -> Result<BundledChainFacts> {
	const ATTEMPTS: usize = 3;

	let mut pauses = Backoff::new(Duration::from_secs(5), Duration::from_secs(10));
	let mut attempts = 0;
	time::retry(
		|| {
			let read = read_chain_facts_over(stack_id, services, attempts);
			attempts += 1;
			let can_try_again = attempts < ATTEMPTS;
			async move {
				match read.await {
					Err(error) if can_try_again && !is_permanent(&error) => {
						ControlFlow::Continue(error)
					},
					read => ControlFlow::Break(read),
				}
			}
		},
		|error| {
			let pause = pauses.next_pause();
			eprintln!("warning: {error:#}, trying again in {} s", pause.as_secs());
			pause
		},
	)
	.await
}

/// Whether `error` is an answer of the chains that reading them again cannot change.
fn is_permanent(error: &anyhow::Error) -> bool {
	error.downcast_ref().is_some_and(ChainFactsReadError::is_permanent)
}

/// Reads the chain facts once, over the RPC node at `node` of each chain's list, which starts
/// again after its last node.
async fn read_chain_facts_over(
	stack_id: &str,
	services: &StackServices,
	node: usize,
) -> Result<BundledChainFacts> {
	const TIMEOUT: Duration = Duration::from_secs(60);

	let mut provider = EmbeddedChainProvider::builder();
	for chain in &services.chains {
		let node = chain.rpc.iter().cycle().nth(node);
		let node = node.with_context(|| format!("the {} chain has no RPC node", chain.role))?;
		provider = provider.chain(chain.genesis_hash, ChainSource::rpc_node(node.parse()?));
	}
	let spawner = Spawner::new(Handle::current());
	let provider = Arc::new(provider.build());
	let read = BundledChainFacts::read(stack_id.to_owned(), services, provider, spawner);
	let read = tokio::time::timeout(TIMEOUT, read).await;
	Ok(read.map_err(|_| anyhow!("the chains did not answer within {} s", TIMEOUT.as_secs()))??)
}

/// Prints the descriptor in `bytes`, read under `pointer` from `stack`, with whether it is
/// signed, stale or expired. Fails when it breaks a rule or is past `expiresAt`.
fn print_report(stack: &str, pointer: &Pointer, bytes: &[u8]) -> Result<()> {
	let accepted =
		accept(pointer, None, Fetched::Document(bytes), unix_now() as i64).map_err(refused)?;
	// `signed` means a signature was checked against a key; `envelope` says the file carries one,
	// so a signed stack read without `--key` is not mistaken for an unsigned one.
	let envelope = matches!(Document::parse(bytes), Ok(Document::Envelope { .. }));
	let report = serde_json::json!({
		"signed": accepted.stack.signed,
		"envelope": envelope,
		"stale": accepted.stale,
		"expired": accepted.expired,
		"descriptor": accepted.stack.descriptor,
	});
	println!("{}", serde_json::to_string_pretty(&report)?);
	if accepted.expired {
		bail!("{stack} is past expiresAt");
	}
	Ok(())
}

async fn bundle(
	stack: &str,
	key: Option<&str>,
	out: &Path,
	skip_same_projection: bool,
	light_specs_out: Option<&Path>,
) -> Result<()> {
	let Some(pointer) = pointer_of(stack, key)? else {
		bail!("bundle needs a link or URL to fetch the stack from");
	};
	let previous = match fs::read(out) {
		Ok(bytes) => Some(bytes),
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
		Err(error) => return Err(error).with_context(|| format!("read {}", out.display())),
	};
	let fetched = fetch(pointer.url().as_str(), FETCH_TIMEOUT)
		.await
		.map_err(|cause| anyhow!("not bundled: {} is unreachable: {cause}", pointer.url()))?;
	let accepted =
		accept(&pointer, previous.as_deref(), Fetched::Document(&fetched), unix_now() as i64)
			.map_err(refused)?;
	match &accepted.status {
		Status::Updated | Status::Unchanged => {},
		Status::Refused(error) => {
			bail!("not bundled: {}, {} is unchanged", refused(error.clone()), out.display())
		},
		status => bail!("not bundled: {}, {} is unchanged", status.code(), out.display()),
	}
	if accepted.expired {
		bail!("not bundled: {} is past expiresAt", pointer.url());
	}
	if accepted.stale {
		eprintln!("warning: {} is past validUntil; its operator should republish", pointer.url());
	}
	let descriptor = &accepted.stack.descriptor;
	ensure_built_in_runnable(&pointer, descriptor)
		.map_err(|error| anyhow!("not bundled: {error}"))?;
	let mut is_current = false;
	if let Some(bytes) = previous.as_deref() {
		let stored_document = Document::parse(bytes).map_err(|error| {
			anyhow!(
				"not bundled: cannot read the tld of {}: {}; remove it to bundle {} on purpose",
				out.display(),
				refused(error),
				pointer.url()
			)
		})?;
		let stored_descriptor = stored_document.descriptor();
		if let Some(reason) = describe_pin_change(stored_descriptor, descriptor) {
			bail!(
				"not bundled: {} {reason}; remove {} to bundle it on purpose",
				pointer.url(),
				out.display()
			);
		}
		is_current = skip_same_projection &&
			open(bytes, &pointer).is_ok() &&
			bundles_same(stored_descriptor, descriptor) &&
			stored_descriptor.expires_at == descriptor.expires_at &&
			stored_descriptor.valid_until == descriptor.valid_until;
	}
	// A copy left in place as current names the same light specs as the
	// fetched one, so these are the specs of the copy at `out` either way.
	if let Some(light_specs_out) = light_specs_out {
		let specs = fetch_light_specs(descriptor)
			.await
			.map_err(|error| anyhow!("not bundled: {error}, {} is unchanged", out.display()))?;
		let mut written = serde_json::to_vec_pretty(&specs)?;
		written.push(b'\n');
		file_access::write_atomically(light_specs_out, &written, FileAccess::Shared)?;
		println!("wrote {}, {} light specs", light_specs_out.display(), specs.len());
	}
	if is_current {
		println!(
			"{} is current: {} sequence {} changes no field truapi-host reads or a build pins",
			out.display(),
			descriptor.id,
			descriptor.sequence
		);
		return Ok(());
	}
	file_access::write_atomically(out, &accepted.document, FileAccess::Shared)?;
	println!("wrote {}, {} sequence {}", out.display(), descriptor.id, descriptor.sequence);
	Ok(())
}

/// The light specs `descriptor` names for the chains the light client runs,
/// by their `sha256`, each fetched and checked against the descriptor. Fails
/// when one is not named, cannot be fetched or fails the check.
async fn fetch_light_specs(descriptor: &Descriptor) -> Result<BTreeMap<String, String>> {
	let mut specs = BTreeMap::new();
	for chain in light_client_chains(descriptor) {
		let role = &chain.role;
		let named = chain
			.light_spec
			.as_ref()
			.with_context(|| format!("{} names no lightSpec for {role}", descriptor.id))?;
		let url = &named.url;
		let bytes = fetch(url, FETCH_TIMEOUT).await.map_err(|cause| {
			anyhow!("the light spec of {role} at {url} is unreachable: {cause}")
		})?;
		chain
			.check_light_spec(&bytes)
			.map_err(|error| anyhow!("the light spec of {role} at {url} is {}", refused(error)))?;
		let spec = String::from_utf8(bytes)
			.with_context(|| format!("the light spec of {role} at {url} is not UTF-8"))?;
		specs.insert(named.sha256.clone(), spec);
	}
	Ok(specs)
}
