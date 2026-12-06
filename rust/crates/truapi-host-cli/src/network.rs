use std::{sync::Arc, time::Duration};

use clap::ValueEnum;
use trinity_stack::Descriptor;
use truapi::platform::{
	ChainExtensionVersion, ExtensionVersionMap, StackChains, StackError, StackIdentity,
};

use crate::{
	chain::{ChainAccess, ChainBackend, StackLightClient},
	stack_descriptor::Roles,
};

mod built_in;
mod checks;
mod polkadot_fork;
mod source;
mod stack;
#[cfg(test)]
mod testing;

#[cfg(test)]
pub use testing::{PEOPLE_LIGHT_SPEC, RELAY_LIGHT_SPEC, light_spec_genesis, serve_light_specs};

pub use built_in::{bundled_light_spec, ensure_built_in_runnable};

/// Networks the headless hosts know by name, each a test network this build
/// ships a signed stack copy of. The CLI account store saves BIP-39 mnemonics
/// in plaintext (`accounts.rs`), which is acceptable because every built-in
/// network has disposable test identities; a `--stack` is assumed to be a test
/// network too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Network {
	/// Paseo Next v2 test network (default).
	#[value(name = "paseo-next-v2")]
	#[default]
	PaseoNextV2,
	/// Previewnet test network.
	#[value(name = "previewnet")]
	Previewnet,
	/// PCF's devnet on Paseo, on the `dot` TLD.
	#[value(name = "pcf-devnet")]
	PcfDevnet,
}

/// Env var supplying `--stack` when the flag is absent; a blank value is unset.
pub const STACK_ENV: &str = "HOST_CLI_STACK";

/// How long a chain check before a command runs waits for a node: an
/// endpoint's genesis probe, and each side of the Polkadot fork comparison.
pub const CHAIN_CHECK_TIMEOUT: Duration = Duration::from_secs(3);

/// `check`'s outcome, or an error once [`CHAIN_CHECK_TIMEOUT`] passes without
/// one.
pub async fn within_check_timeout<T>(
	check: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
	tokio::time::timeout(CHAIN_CHECK_TIMEOUT, check).await.unwrap_or_else(|_| {
		Err(anyhow::anyhow!("no answer within {}s", CHAIN_CHECK_TIMEOUT.as_secs()))
	})
}

/// The namespace no stack runs under, since it may contain sessions of real
/// Polkadot identities.
const POLKADOT_NAMESPACE: &str = "polkadot";

/// The product namespace of the stack `id`: `id` without a trailing `-fork`,
/// except that the `polkadot-fork` namespace is its full `id` rather than the
/// `polkadot` one.
fn namespace_of(id: &str) -> &str {
	id.strip_suffix("-fork")
		.filter(|source| *source != POLKADOT_NAMESPACE)
		.unwrap_or(id)
}

/// Where a command's network comes from: `--chain-backend`, and `--network`
/// or `--stack`. Built only by [`NetworkSource::new`], which refuses the
/// flag combinations no command can run.
pub struct NetworkSource {
	chain_access: ChainAccess,
	network: NetworkChoice,
}

/// The network a command runs on, before anything is fetched.
enum NetworkChoice {
	/// `--network`, or paseo-next-v2 when no stack is given.
	BuiltIn(Network),
	/// `--stack` or [`STACK_ENV`].
	Stack(StackArg),
}

/// A `--stack` value and where it came from, for error messages.
#[derive(Clone)]
pub struct StackArg {
	/// A descriptor URL, a stack link or a local descriptor file.
	pub value: String,
	/// `--stack` or [`STACK_ENV`].
	pub source: &'static str,
}

/// The stack a command runs against, connected to over `--chain-backend`.
/// Built only by [`Stack::new`], which decodes every field the accessors
/// read, so none of them fails.
#[derive(Debug)]
pub struct Stack {
	stack_id: String,
	descriptor: Descriptor,
	/// Set exactly when the stack runs on the light client.
	light_client: Option<Arc<StackLightClient>>,
	chains: Roles<ChainEndpoint>,
	identity_backend: String,
	pop_controller: [u8; 20],
}

/// A chain's genesis hash and the WebSocket RPC URL to connect to it at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainEndpoint {
	pub genesis: [u8; 32],
	pub ws: String,
}

// Exact endpoint/identity pairs from brevity-chain presets.rs and
// remote_config.json (chains_v2) at d504259b60b88ca42f70a8378186a714887ef19f.
// HOP is not a chain RPC or bitswap service; never infer it from an RPC URL.
const PASEO_HOP_BULLETIN: [u8; 32] = [
	0x8c, 0xfe, 0x67, 0x17, 0xdc, 0x4b, 0xec, 0xfd, 0xa2, 0xe1, 0x3c, 0x48, 0x8a, 0x1e, 0x20, 0x61,
	0xff, 0x2d, 0xfe, 0xe9, 0x6e, 0x7d, 0x03, 0x11, 0x57, 0xf7, 0x2d, 0x36, 0x71, 0x6c, 0x0a, 0x22,
];
const PASEO_HOP_ENDPOINTS: &[HopEndpoint] = &[
	HopEndpoint { bulletin_genesis: PASEO_HOP_BULLETIN, ws: "wss://paseo-hop-next-0.polkadot.io" },
	HopEndpoint { bulletin_genesis: PASEO_HOP_BULLETIN, ws: "wss://paseo-hop-next-1.polkadot.io" },
];

// This snapshot identifies a newer Previewnet Bulletin than the bundled stack.
// Keep the exact pair: no HOP authority exists until its chain identity matches.
const PREVIEWNET_HOP_ENDPOINTS: &[HopEndpoint] = &[HopEndpoint {
	bulletin_genesis: [
		0x11, 0x44, 0xac, 0xd2, 0x7f, 0x0e, 0x5b, 0x2c, 0x88, 0xda, 0x7d, 0xc1, 0x2c, 0x11, 0x1e,
		0x39, 0x69, 0x83, 0xde, 0xc0, 0x36, 0xcc, 0xfb, 0x42, 0xda, 0x5b, 0xbb, 0x0d, 0xd7, 0x10,
		0x4e, 0x89,
	],
	ws: "wss://previewnet.substrate.dev/bulletin",
}];

/// A trusted HOP relay and the exact Bulletin chain it serves.
#[derive(Debug, Clone, Copy)]
pub struct HopEndpoint {
	pub bulletin_genesis: [u8; 32],
	pub ws: &'static str,
}

impl Stack {
	/// The product namespace, where the CLI stores this network's state: the
	/// descriptor's `id` without a trailing `-fork`, so a fork shares its
	/// source's state, except that the `polkadot-fork` namespace is its full
	/// `id`.
	pub fn namespace(&self) -> &str {
		namespace_of(&self.descriptor.id)
	}

	/// The network's dotNS TLD without the dot, as its runtimes report it in
	/// `NetworkSuffix.NetworkSuffix`. Every reserved RFC-0022 identity the CLI
	/// derives ends in it (`peopl.<tld>` account and keys), so a person the CLI
	/// creates here is the same person a phone derives from that seed on this
	/// network.
	pub fn tld(&self) -> &str {
		&self.descriptor.tld
	}

	/// Each role's genesis hash: the chain `feature_supported` and the core's
	/// stack name for the role, and its routing key. Asset Hub's is also the
	/// genesis the CLI's Asset Hub extrinsics sign in `CheckGenesis`.
	pub fn genesis(&self) -> Roles<[u8; 32]> {
		let Roles { people, asset_hub, bulletin } = &self.chains;
		Roles { people: people.genesis, asset_hub: asset_hub.genesis, bulletin: bulletin.genesis }
	}

	/// Each role's endpoint: its genesis hash and first RPC URL.
	pub fn chains(&self) -> &Roles<ChainEndpoint> {
		&self.chains
	}

	/// Pinned HOP relays for this exact Bulletin identity and live route.
	///
	/// A custom/forked stack must not inherit a live relay merely by sharing its
	/// namespace or genesis hash. Unknown/reset chains fail closed until their
	/// trusted endpoint/identity pair is updated independently of generic RPC.
	pub fn hop_endpoints(&self) -> &'static [HopEndpoint] {
		let bulletin = &self.chains.bulletin;
		let endpoints = match (self.descriptor.id.as_str(), bulletin.ws.as_str()) {
			("paseo-next-v2", "wss://paseo-bulletin-next-rpc.polkadot.io") => PASEO_HOP_ENDPOINTS,
			("previewnet", "wss://previewnet.substrate.dev/bulletin") => PREVIEWNET_HOP_ENDPOINTS,
			_ => return &[],
		};
		if endpoints.iter().all(|endpoint| endpoint.bulletin_genesis == bulletin.genesis) {
			endpoints
		} else {
			&[]
		}
	}

	/// Identity backend base URL including `/api/v1`, from the stack's `dub`
	/// service.
	pub fn identity_backend(&self) -> &str {
		&self.identity_backend
	}

	/// The `DotnsPopController` address, the stack's `dotns.popController`.
	pub fn pop_controller(&self) -> [u8; 20] {
		self.pop_controller
	}

	/// How this run reaches the chains, from `--chain-backend`.
	pub fn chain_backend(&self) -> ChainBackend {
		match self.light_client {
			Some(_) => ChainBackend::LightClient,
			None => ChainBackend::Rpc,
		}
	}

	/// The stack's light client, when it runs on one.
	pub fn light_client(&self) -> Option<&StackLightClient> {
		self.light_client.as_deref()
	}

	/// The stack's light client for a chain provider to hold. Every provider
	/// built from this stack shares the one client, so a chain syncs once.
	pub fn share_light_client(&self) -> Option<Arc<StackLightClient>> {
		self.light_client.clone()
	}

	/// The identity of the pointer the descriptor was read from, and the
	/// descriptor's `generation`.
	pub fn identity(&self) -> StackIdentity {
		StackIdentity { id: self.stack_id.clone(), generation: self.descriptor.generation.clone() }
	}

	/// The stack the core runs on: the descriptor's `network` and TLD, and the
	/// People, Bulletin and Asset Hub chains the CLI serves. It serves no Relay.
	///
	/// Allows Polkadot's reserved values, which the CLI checks itself, so call
	/// it only on a stack from [`NetworkSource::resolve_checked`].
	pub fn core_stack(&self) -> Result<truapi::platform::Stack, StackError> {
		let genesis = self.genesis();
		let chains = StackChains {
			relay: None,
			asset_hub: genesis.asset_hub,
			people: genesis.people,
			bulletin: genesis.bulletin,
		};
		truapi::platform::Stack::new(
			self.identity(),
			self.descriptor.network.clone(),
			self.descriptor.tld.clone(),
			chains,
			true,
		)
	}

	/// The chains this network builds as V5 general transactions: People and
	/// Asset Hub, both on pipeline 1, the one that declares their authorizers.
	/// The mobile apps read the same from remote config.
	pub fn extension_versions(&self) -> ExtensionVersionMap {
		let genesis = self.genesis();
		ExtensionVersionMap {
			chains: vec![
				ChainExtensionVersion { genesis_hash: genesis.people, extension_version: 1 },
				ChainExtensionVersion { genesis_hash: genesis.asset_hub, extension_version: 1 },
			],
		}
	}
}

#[cfg(test)]
mod tests;
