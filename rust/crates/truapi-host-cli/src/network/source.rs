//! How a command's [`NetworkSource`] becomes the network it runs against.
//!
//! The core runs every stack, and the CLI keeps each stack's newest copy in
//! its state directory.

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Result, anyhow, bail, ensure};
use trinity_stack::{DEFAULT_LINK_BASE, Pointer};
use truapi::{
	platform::{ReservedValuesPolicy, StackError, StackRefresh, StackRefreshOutcome},
	time::{RealTimer, SystemClock},
};

use super::{
	AllowReservedValues, DescriptorRefresh, Network, NetworkChoice, NetworkSource,
	PRE_START_FETCH_TIMEOUT, Stack, StackArg,
	built_in::built_in_key,
	checks::verify_chains,
	host::CliStackHost,
	records::StackRecordFile,
	stack::{LightSpecs, routes, state_directory_of},
};
use crate::{
	chain::ChainAccess,
	stack_descriptor::{FETCH_TIMEOUT, local_file_id, pointer_of, read_local_descriptor},
};

/// A stack published at a URL: its pointer, for a built-in network the copy
/// of its descriptor this build ships, and the policy on reserved values the
/// core runs it under.
struct Published {
	pointer: Pointer,
	shipped: Option<&'static [u8]>,
	reserved_values: ReservedValuesPolicy,
}

impl NetworkSource {
	/// `--chain-backend` with `--network` or the stack, keeping each stack's
	/// state under `state_base`, `<base-path>/v2`. `allow_reserved_values` is
	/// `--allow-reserved-values` when it was set, which lets a stack this
	/// build ships no copy of name Polkadot's genesis hashes or the `dot` TLD,
	/// as a fork of Polkadot does. Fails for `--network` with a stack and for
	/// `--allow-reserved-values` without one, in a message that names where
	/// the stack or the flag came from.
	pub fn new(
		chain_access: ChainAccess,
		network: Option<Network>,
		stack: Option<StackArg>,
		allow_reserved_values: Option<AllowReservedValues>,
		state_base: PathBuf,
	) -> Result<Self> {
		let network = match (network, stack) {
			(Some(_), Some(StackArg { source, .. })) => {
				bail!("--network cannot be used with {source}; unset one of them")
			},
			(None, Some(stack)) => NetworkChoice::Stack { stack, allow_reserved_values },
			(network, None) => {
				if let Some(AllowReservedValues { source }) = allow_reserved_values {
					bail!(
						"{source} applies only to a --stack; a built-in network has its own policy"
					);
				}
				NetworkChoice::BuiltIn(network.unwrap_or_default())
			},
		};
		Ok(Self { chain_access, network, state_base })
	}

	/// The network a command runs against once its chains pass the checks.
	///
	/// When an endpoint or light spec fails them, the descriptor is fetched
	/// again and the checks repeat once on the copy it brings. Fails as
	/// [`Self::resolve`] and [`verify_chains`] do.
	pub async fn resolve_checked(&self) -> Result<Stack> {
		let stack = self.open().await?;
		let Err(error) = verify_chains(&stack).await? else {
			return Ok(stack.kept_current());
		};
		let Some(DescriptorRefresh { refresh, host }) = &stack.refresh else {
			return Err(error);
		};
		tracing::info!("{error}; fetching the stack's descriptor again");
		let held = refresh.descriptor().sequence;
		let status = refresh.fetch_now(host).await;
		host.warn_if_refused(&status);
		if !status.restart_required && refresh.descriptor().sequence == held {
			return Err(error);
		}
		let stack = self.open().await?;
		verify_chains(&stack).await??;
		Ok(stack.kept_current())
	}

	/// [`Self::resolve_checked`] without contacting any chain.
	///
	/// Fails when the stack is past `expiresAt`, when the CLI cannot run it,
	/// and for a `--stack` that cannot be read.
	pub async fn resolve(&self) -> Result<Stack> {
		Ok(self.open().await?.kept_current())
	}

	/// The stack, with nothing refreshing it yet: a refresh started now could
	/// have its fetch out when [`Self::resolve_checked`] asks for one.
	async fn open(&self) -> Result<Stack> {
		match &self.network {
			NetworkChoice::BuiltIn(network) => {
				self.open_published(&Published::built_in(*network, network.pointer())).await
			},
			NetworkChoice::Stack { stack, allow_reserved_values } => self
				.open_stack(&stack.value, allow_reserved_values.as_ref())
				.await
				.map_err(|error| anyhow!("{}: {error:#}", stack.source)),
		}
	}

	/// A `--stack` value: a built-in network's link, bare URL or keyless
	/// link is that network, state and policy on reserved values included,
	/// fetched from the URL given; any other link or URL is imported, and
	/// anything else is a local descriptor file. Both are allowed reserved
	/// values when `allow_reserved_values` is set, which is refused for a
	/// built-in network and for a stack that names no reserved value.
	async fn open_stack(
		&self,
		value: &str,
		allow_reserved_values: Option<&AllowReservedValues>,
	) -> Result<Stack> {
		let reserved_values = ReservedValuesPolicy {
			allowed: allow_reserved_values.is_some(),
			..ReservedValuesPolicy::default()
		};
		let key = built_in_key(value);
		let stack = match pointer_of(value, key.as_deref())? {
			None => self.local(value, &reserved_values).await?,
			Some(pointer) => match Network::of_stack(&pointer.stack_id()) {
				Some(network) => {
					if let Some(AllowReservedValues { source }) = allow_reserved_values {
						bail!(
							"{value} is the built-in network {}, which has its own policy on \
							 reserved values; run it without {source}",
							network.name()
						);
					}
					return self.open_published(&Published::built_in(network, pointer)).await;
				},
				None => {
					self.open_published(&Published { pointer, shipped: None, reserved_values })
						.await?
				},
			},
		};
		match allow_reserved_values {
			Some(AllowReservedValues { source }) if !needs_reserved_values(&stack) => bail!(
				"{value} names none of Polkadot's genesis hashes or the dot TLD; run it without \
				 {source}, which would pin it to its first copy"
			),
			Some(_) | None => Ok(stack),
		}
	}

	/// The stack `published` names, run by the core from the copy it holds.
	///
	/// The copy is fetched first when it is due, since a command can exit
	/// before a background fetch is stored. That fetch waits at most
	/// [`PRE_START_FETCH_TIMEOUT`], and a newer copy runs at once.
	async fn open_published(&self, published: &Published) -> Result<Stack> {
		let mut refresh = self.load(published).await?;
		if refresh.fetch_is_due() {
			refresh = self.fetched(refresh, published).await?;
		}
		self.running(refresh, published.pointer.clone())
	}

	/// The core's refresh of `published`, from the copy it holds. An imported
	/// stack the CLI keeps no copy of is fetched first.
	async fn load(&self, published: &Published) -> Result<StackRefresh> {
		let Published { pointer, shipped, reserved_values } = published;
		let (link, records) = (pointer.to_link(DEFAULT_LINK_BASE), self.records(pointer));
		let refresh = match shipped {
			Some(shipped) => {
				StackRefresh::load(
					&link,
					shipped,
					reserved_values.clone(),
					Box::new(records),
					Arc::new(RealTimer),
					Box::new(SystemClock),
				)
				.await
			},
			None => {
				StackRefresh::import(
					&link,
					reserved_values.clone(),
					Box::new(records),
					&self.host(pointer.clone(), FETCH_TIMEOUT),
					Arc::new(RealTimer),
					Box::new(SystemClock),
				)
				.await
			},
		};
		refresh.map_err(naming_the_flag)
	}

	/// `refresh` after one fetch of its descriptor that waits at most
	/// [`PRE_START_FETCH_TIMEOUT`] for the server, loaded again when the fetch
	/// stored a copy that changes the stack.
	async fn fetched(&self, refresh: StackRefresh, published: &Published) -> Result<StackRefresh> {
		let url = published.pointer.url();
		tracing::info!("fetching the stack descriptor at {url} before the command runs");
		let host = self.host(published.pointer.clone(), PRE_START_FETCH_TIMEOUT);
		let status = refresh.fetch_now(&host).await;
		host.warn_if_refused(&status);
		if let Some(StackRefreshOutcome::Unreachable { reason }) = &status.last_refresh {
			tracing::info!(
				"the stack descriptor could not be fetched ({reason}); using the copy held"
			);
		}
		if !status.restart_required {
			return Ok(refresh);
		}
		drop(refresh);
		self.load(published).await
	}

	/// A local descriptor file under `reserved_values`, read as it is and
	/// never refreshed.
	async fn local(&self, path: &str, reserved_values: &ReservedValuesPolicy) -> Result<Stack> {
		let id = local_file_id(path)?;
		let descriptor = read_local_descriptor(path).await?;
		let core = truapi::platform::Stack::local(id, &descriptor, reserved_values)
			.map_err(naming_the_flag)?;
		Stack::new(core, None, descriptor, &self.chain_access)
	}

	fn running(&self, refresh: StackRefresh, pointer: Pointer) -> Result<Stack> {
		let status = refresh.status();
		let url = pointer.url();
		ensure!(!status.expired, "the stack at {url} is past expiresAt; it has shut down");
		if status.stale {
			tracing::warn!(
				"the stack descriptor at {url} in use is past validUntil; its operator should \
				 republish"
			);
		}
		let (core, descriptor) = (refresh.stack(), refresh.descriptor());
		let host = self.host(pointer, FETCH_TIMEOUT).started_on(routes(&descriptor)?);
		let refresh = DescriptorRefresh { refresh, host };
		Stack::new(core, Some(refresh), descriptor, &self.chain_access)
	}

	fn records(&self, pointer: &Pointer) -> StackRecordFile {
		StackRecordFile::new(self.state_base.join(state_directory_of(&pointer.stack_id())))
	}

	/// The host of `pointer`'s stack for this run, whose fetches wait at most
	/// `timeout` for the server.
	fn host(&self, pointer: Pointer, timeout: Duration) -> CliStackHost {
		let light_specs = match self.chain_access {
			ChainAccess::Rpc => LightSpecs::NotRequired,
			ChainAccess::LightClient { .. } => LightSpecs::Required,
		};
		CliStackHost::new(pointer, light_specs, timeout)
	}
}

impl Published {
	/// `network`'s stack published at `pointer`, under the network's own
	/// policy on reserved values.
	fn built_in(network: Network, pointer: Pointer) -> Self {
		Self {
			pointer,
			shipped: Some(network.bundle()),
			reserved_values: network.reserved_values(),
		}
	}
}

/// Whether the core runs `stack` only when it is allowed reserved values, as
/// a stack that names Polkadot's genesis hashes or the `dot` TLD is.
fn needs_reserved_values(stack: &Stack) -> bool {
	let unreserved = ReservedValuesPolicy::default();
	let started =
		truapi::platform::Stack::local(stack.core.id().to_owned(), &stack.descriptor, &unreserved);
	matches!(started, Err(StackError::ReservedTld { .. } | StackError::ReservedGenesis { .. }))
}

/// `error`, naming the flag that allows a stack Polkadot's reserved values
/// when the stack names one.
fn naming_the_flag(error: StackError) -> anyhow::Error {
	match error {
		StackError::ReservedTld { .. } | StackError::ReservedGenesis { .. } => {
			anyhow!("{error}; pass --allow-reserved-values to run a fork of Polkadot")
		},
		error => error.into(),
	}
}

#[cfg(test)]
mod tests;
