//! Host build configs, for `stack verify --config` and `stack chain-facts`:
//! [`read`] reads a `*.build.json` file with the core's reader,
//! [`launch_services`] gives what an app built with it launches with,
//! [`check`] checks it against its descriptor copy, and [`check_chain_facts`]
//! checks the chain facts a build ships beside that copy.

use std::path::Path;

use anyhow::{Context, Result, bail};
use truapi::{
	platform::{BuildConfig, BundledChainFacts, Stack, StackRefresh, StackServices},
	time::{RealTimer, SystemClock},
};

use crate::stack_descriptor::{needs_reserved_values, refused};

/// The config in the file at `path`.
///
/// Fails when the file cannot be read or the core refuses it as a config.
pub fn read(path: &Path) -> Result<BuildConfig> {
	let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
	BuildConfig::parse(&bytes).with_context(|| format!("{} is not a build config", path.display()))
}

/// The services a native app built with `config` and `copy`, the bytes of its
/// descriptor copy, launches with on a fresh install.
///
/// Fails when that app would stop at launch, as when `copy` lacks a service it
/// needs.
pub fn launch_services(config: &BuildConfig, copy: &[u8]) -> Result<StackServices> {
	futures::executor::block_on(StackRefresh::launch_services_on(
		config.pointer().clone(),
		copy,
		config.reserved_values().clone(),
		config.app_ids().clone(),
		None,
		&RealTimer,
		&SystemClock,
	))
	.with_context(|| {
		let copy_name = config.descriptor_file_name();
		format!("a native app built with {copy_name} would stop at launch")
	})
}

/// Checks that a build can ship `config` with `copy`, the bytes of its
/// descriptor copy.
///
/// Fails when the core would refuse the two together: the copy does not
/// verify under the link's key when it carries one, or the policy or the
/// copy breaks a rule the core holds a bundled stack to. Also fails when the
/// policy allows reserved values but the stack names none, which the core
/// accepts: it pins a stack allowed them to its bundled copy, so a testnet
/// allowed them would no longer follow a wipe. It also fails when
/// `paymentAssetIds` names a role the copy has no chain for, which the core
/// ignores, or is set but leaves the core no payment asset to give the app, as
/// when it lacks the chain that runs Coinage.
/// It fails when the copy lacks a service a native app launches with, such
/// as the DUB or the Coinage instance, since a fresh install of that app
/// would stop at launch.
/// `validUntil` and `expiresAt` are not checked.
pub fn check(config: &BuildConfig, copy: &[u8]) -> Result<()> {
	let copy_name = config.descriptor_file_name();
	Stack::bundled(config.pointer(), copy, config.reserved_values())
		.with_context(|| format!("the core refuses this config with {copy_name}"))?;
	let services = launch_services(config, copy)?;
	let descriptor = trinity_stack::open(copy, config.pointer()).map_err(refused)?.descriptor;
	if config.reserved_values().allowed &&
		!needs_reserved_values(&config.pointer().stack_id(), &descriptor)
	{
		bail!(
			"{copy_name} names none of Polkadot's genesis hashes or the dot TLD; set \
			 reservedValues.allowed to false, since allowing them would pin the stack to its \
			 bundled copy"
		);
	}
	let payment_asset_ids = config.app_ids().payment_asset();
	if let Some(role) = payment_asset_ids.keys().find(|role| descriptor.chain(role).is_none()) {
		bail!("paymentAssetIds names the role {role}, but {copy_name} has no chain with it");
	}
	if !payment_asset_ids.is_empty() && services.payment_asset.is_none() {
		bail!(
			"paymentAssetIds is set, but the core keeps no payment asset of {copy_name} under it; \
			 that needs a payment asset issued on a chain with a para id other than the one \
			 running Coinage, and an id for the chain running Coinage"
		);
	}
	Ok(())
}

/// Checks that a build can ship `file`, the bytes of a chain facts file, beside
/// `copy`, the bytes of `config`'s descriptor copy.
///
/// Fails when the core refuses the config and copy together, when the file does
/// not parse, or when it says nothing of one of the copy's chains or of the
/// asset the stack pays in, as with a file written for another stack. A new
/// install would then lack a token or the payment asset until the core has read
/// the chains, and never get that chain's address prefix.
pub fn check_chain_facts(config: &BuildConfig, copy: &[u8], file: &[u8]) -> Result<()> {
	let copy_name = config.descriptor_file_name();
	let services = launch_services(config, copy)?;
	let bundled = BundledChainFacts::parse(file)
		.context("the chain facts are not a file `stack chain-facts` writes")?;
	let facts = bundled.facts_of(&services);
	if let Some(chain) = services.chains.iter().find(|chain| !facts.contains_key(&chain.role)) {
		bail!(
			"the chain facts say nothing of the {} chain of {copy_name}; write them again with \
			 `stack chain-facts`",
			chain.role
		);
	}
	if let Some(asset) = &services.payment_asset &&
		!bundled.describes(&services)
	{
		bail!(
			"the chain facts say nothing of asset {} in {}, which {copy_name} pays in; write them \
			 again with `stack chain-facts`",
			asset.id,
			asset.pallet
		);
	}
	Ok(())
}

#[cfg(test)]
mod tests;
