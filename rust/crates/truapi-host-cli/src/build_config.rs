//! Host build configs, as `stack verify --config` checks them: [`read`] reads
//! a `*.build.json` file with the core's reader, and [`check`] checks it
//! against its descriptor copy.

use std::path::Path;

use anyhow::{Context, Result, bail};
use truapi::{
	platform::{BuildConfig, Stack, StackRefresh},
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

/// Checks that a build can ship `config` with `copy`, the bytes of its
/// descriptor copy.
///
/// Fails when the core would refuse the two together: the copy does not
/// verify under the link's key when it carries one, or the policy or the
/// copy breaks a rule the core holds a bundled stack to. Also fails when the
/// policy allows reserved values but the stack names none, which the core
/// accepts: it pins a stack allowed them to its bundled copy, so a testnet
/// allowed them would no longer follow a wipe. Fails too when the copy lacks
/// a service a native app launches with, such as the DUB or the Coinage
/// instance, since a fresh install of that app would stop at launch.
/// `validUntil` and `expiresAt` are not checked.
pub fn check(config: &BuildConfig, copy: &[u8]) -> Result<()> {
	let copy_name = config.descriptor_file_name();
	Stack::bundled(config.pointer(), copy, config.reserved_values())
		.with_context(|| format!("the core refuses this config with {copy_name}"))?;
	futures::executor::block_on(StackRefresh::launch_services_on(
		config.pointer().clone(),
		copy,
		config.reserved_values().clone(),
		None,
		&RealTimer,
		&SystemClock,
	))
	.with_context(|| format!("a native app built with {copy_name} would stop at launch"))?;
	if config.reserved_values().allowed {
		let descriptor = trinity_stack::open(copy, config.pointer()).map_err(refused)?.descriptor;
		if !needs_reserved_values(&config.pointer().stack_id(), &descriptor) {
			bail!(
				"{copy_name} names none of Polkadot's genesis hashes or the dot TLD; set \
				 reservedValues.allowed to false, since allowing them would pin the stack to its \
				 bundled copy"
			);
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests;
