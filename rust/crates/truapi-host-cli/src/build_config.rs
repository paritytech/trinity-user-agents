//! Host build configs: the stack a host build runs and the build's policy on
//! reserved values, in a `*.build.json` file with the stack's descriptor copy,
//! `<name>.json`, beside it. [`BuildConfig::read`] reads one, and
//! [`BuildConfig::check`] checks it against that copy.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use trinity_stack::{DEFAULT_LINK_BASE, Pointer};
use truapi::platform::{ReservedValuesPolicy, Stack};

use crate::stack_descriptor::{needs_reserved_values, refused};

/// The format version this CLI reads.
const VERSION: u32 = 1;

/// A host build config: the stack the build runs, by its descriptor copy's
/// file name and its link, and the build's policy on reserved values.
pub struct BuildConfig {
	name: String,
	pointer: Pointer,
	reserved_values: ReservedValuesPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ConfigFile {
	#[serde(rename = "$v")]
	version: u32,
	name: String,
	link: String,
	reserved_values: ReservedValuesFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ReservedValuesFile {
	allowed: bool,
	#[serde(default)]
	extra_genesis_hashes: Vec<String>,
	#[serde(default)]
	extra_tlds: Vec<String>,
}

impl BuildConfig {
	/// The config in the file at `path`.
	///
	/// Fails when the file cannot be read or is not a version 1 config: a
	/// field it does not define or a missing required one, a `name` outside
	/// `[a-z0-9][a-z0-9-]*`, a `link` that does not parse or carries no key,
	/// or an extra genesis hash that is not 32 bytes of 0x-prefixed hex.
	pub fn read(path: &Path) -> Result<Self> {
		let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
		Self::parse(&bytes).with_context(|| format!("{} is not a build config", path.display()))
	}

	fn parse(bytes: &[u8]) -> Result<Self> {
		let file: ConfigFile = serde_json::from_slice(bytes)?;
		if file.version != VERSION {
			bail!("$v is {}; this truapi-host reads {VERSION}", file.version);
		}
		if !is_copy_name(&file.name) {
			bail!(
				"name {:?} is not lowercase letters, digits and hyphens starting with a letter or \
				 digit",
				file.name
			);
		}
		let pointer = Pointer::from_link(&file.link).map_err(refused)?;
		if pointer.key().is_none() {
			bail!("link {} carries no key, and a build ships only a signed stack", file.link);
		}
		let extra_genesis_hashes = file
			.reserved_values
			.extra_genesis_hashes
			.iter()
			.map(|hash| parse_genesis_hash(hash))
			.collect::<Result<Vec<[u8; 32]>>>()?;
		let reserved_values = ReservedValuesPolicy {
			allowed: file.reserved_values.allowed,
			extra_genesis_hashes,
			extra_tlds: file.reserved_values.extra_tlds,
		};
		Ok(Self { name: file.name, pointer, reserved_values })
	}

	/// The stack's pointer, from the config's `link`.
	pub fn pointer(&self) -> &Pointer {
		&self.pointer
	}

	/// The descriptor copy that the config at `config_path` names:
	/// `<name>.json` in the same directory.
	pub fn copy_path(&self, config_path: &Path) -> PathBuf {
		config_path.with_file_name(format!("{}.json", self.name))
	}

	/// Checks that a build can ship this config with `copy`, the bytes of its
	/// descriptor copy.
	///
	/// Fails when the core would refuse the two together: the copy does not
	/// verify under the link's key, or the policy or the copy breaks a rule
	/// the core holds a bundled stack to. Also fails when the policy allows
	/// reserved values but the stack names none, which the core accepts: it
	/// pins a stack allowed them to its bundled copy, so a testnet allowed
	/// them would no longer follow a wipe. `validUntil` and `expiresAt` are
	/// not checked.
	pub fn check(&self, copy: &[u8]) -> Result<()> {
		let link = self.pointer.to_link(DEFAULT_LINK_BASE);
		Stack::bundled(&link, copy, &self.reserved_values)
			.with_context(|| format!("the core refuses this config with {}.json", self.name))?;
		if self.reserved_values.allowed {
			let descriptor = trinity_stack::open(copy, &self.pointer).map_err(refused)?.descriptor;
			if !needs_reserved_values(&self.pointer.stack_id(), &descriptor) {
				bail!(
					"{}.json names none of Polkadot's genesis hashes or the dot TLD; set \
					 reservedValues.allowed to false, since allowing them would pin the stack \
					 to its bundled copy",
					self.name
				);
			}
		}
		Ok(())
	}
}

/// Whether `name` can name a descriptor copy. It has no dot, so no copy is
/// named like a config.
fn is_copy_name(name: &str) -> bool {
	let mut characters = name.chars();
	characters
		.next()
		.is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit()) &&
		characters.all(|rest| rest.is_ascii_lowercase() || rest.is_ascii_digit() || rest == '-')
}

fn parse_genesis_hash(text: &str) -> Result<[u8; 32]> {
	let mut hash = [0u8; 32];
	text.strip_prefix("0x")
		.and_then(|digits| hex::decode_to_slice(digits, &mut hash).ok())
		.ok_or_else(|| anyhow!("extra genesis hash {text} is not 32 bytes of 0x-prefixed hex"))?;
	Ok(hash)
}

#[cfg(test)]
mod tests;
