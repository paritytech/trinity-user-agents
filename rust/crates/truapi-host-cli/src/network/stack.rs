//! The checks that make a descriptor a [`Stack`] the CLI can run on.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use trinity_stack::Descriptor;

use super::{ChainEndpoint, DescriptorRefresh, Network, POLKADOT_NAMESPACE, Stack, namespace_of};
use crate::{
	chain::{ChainAccess, StackLightClient},
	stack_descriptor::{ROLE_NAMES, Roles, light_client_chains},
};

/// What the CLI reads from a descriptor to reach the stack's chains and
/// services.
#[derive(Clone)]
pub struct Routes {
	/// People, Asset Hub and Bulletin: each one's genesis hash and one of its
	/// RPC URLs, picked at random so the runs on a stack spread over them.
	pub chains: Roles<ChainEndpoint>,
	/// The identity backend: the `dub` service's URL with `/api/v1`.
	pub identity_backend: String,
	/// The `dotns.popController` address.
	pub pop_controller: [u8; 20],
}

/// The chains and services the CLI reads from `descriptor`.
///
/// Each call picks every chain's RPC URL again. Fails when People, Asset Hub
/// or Bulletin is missing, when the namespace is not a lowercase label or is
/// the `polkadot` one, and when the stack has no `dub` service or no
/// `dotns.popController`. The namespace is printed in the terminal UI and
/// logs, and the descriptor's `id` is not checked anywhere else.
///
/// # Panics
///
/// When a chain lists no RPC URL, which a verified descriptor never does.
pub fn routes(descriptor: &Descriptor) -> Result<Routes> {
	use rand::seq::SliceRandom;

	let id = &descriptor.id;
	ensure!(
		id != POLKADOT_NAMESPACE,
		"a stack cannot run under the {POLKADOT_NAMESPACE} namespace, which would present it as \
		 Polkadot; use a stack with another id"
	);
	ensure!(
		truapi::platform::is_dns_label(namespace_of(id)),
		"the stack id {id:?} is not a lowercase label to print as the network's name"
	);
	let chains = ROLE_NAMES.try_map(|role| {
		let chain = descriptor
			.chain(role)
			.with_context(|| format!("the {id} stack has no {role} chain"))?;
		let ws = chain
			.rpc
			.choose(&mut rand::thread_rng())
			.expect("a verified descriptor lists an endpoint for every chain")
			.clone();
		anyhow::Ok(ChainEndpoint { genesis: chain.genesis(), ws })
	})?;
	let dub = descriptor.service("dub").with_context(|| {
		format!("the {id} stack has no dub service, which the CLI uses as its identity backend")
	})?;
	let identity_backend = format!("{}/api/v1", dub.urls[0].trim_end_matches('/'));
	let pop_controller = descriptor.dotns_address("popController").with_context(|| {
		format!(
			"the {id} stack has no dotns.popController, which the CLI resolves usernames through"
		)
	})?;
	Ok(Routes { chains, identity_backend, pop_controller })
}

/// Whether a descriptor the CLI runs must name a light spec for each chain the
/// light client runs.
#[derive(Clone, Copy)]
pub enum LightSpecs {
	/// It must, as for a run on the light client, or a built-in network's
	/// copy, which has to run on either backend.
	Required,
	/// It need not, as for a run over RPC.
	NotRequired,
}

/// Why the CLI cannot run on `descriptor`, or `None` when it can: [`routes`]
/// fails, or `light_specs` requires them and the descriptor names no light
/// spec for a chain the light client runs.
pub fn unrunnable(descriptor: &Descriptor, light_specs: LightSpecs) -> Option<String> {
	if let Err(error) = routes(descriptor) {
		return Some(format!("{error:#}"));
	}
	let LightSpecs::Required = light_specs else { return None };
	let missing = light_client_chains(descriptor).find(|chain| chain.light_spec.is_none())?;
	let role = &missing.role;
	Some(format!("it names no lightSpec for {role}, which the light client needs"))
}

/// The directory under `<base-path>/v2` that holds the state of the stack
/// with `stack_id`: a built-in network's name, or `stack-` and the first 32
/// hex digits of the SHA-256 of `stack_id`.
pub fn state_directory_of(stack_id: &str) -> String {
	match Network::of_stack(stack_id) {
		Some(network) => network.name().to_owned(),
		None => {
			let digest = Sha256::digest(stack_id.as_bytes());
			format!("stack-{}", hex::encode(&digest[..16]))
		},
	}
}

impl Stack {
	/// The stack `core` runs, from `descriptor`, the same copy, connected to
	/// over `chain_access`, and kept current by `refresh` when it is not a
	/// local file. The core runs it without its relay, which the CLI does not
	/// serve. Fails as [`routes`] does, and on the light client as
	/// [`StackLightClient::new`] does.
	///
	/// # Panics
	///
	/// As [`routes`] does.
	pub fn new(
		core: truapi::platform::Stack,
		refresh: Option<DescriptorRefresh>,
		descriptor: Descriptor,
		chain_access: &ChainAccess,
	) -> Result<Self> {
		let routes = routes(&descriptor)?;
		let refresh = refresh.map(|refresh| DescriptorRefresh {
			host: refresh.host.started_on(routes.clone()),
			..refresh
		});
		let Routes { chains, identity_backend, pop_controller } = routes;
		let light_client = match chain_access {
			ChainAccess::Rpc => None,
			ChainAccess::LightClient { spec_directory } => {
				Some(Arc::new(StackLightClient::new(&descriptor, &chains, spec_directory.clone())?))
			},
		};
		Ok(Self {
			state_directory: state_directory_of(core.id()),
			core: core.without_relay(),
			refresh,
			light_client,
			descriptor,
			chains,
			identity_backend,
			pop_controller,
		})
	}
}

#[cfg(test)]
mod tests;
