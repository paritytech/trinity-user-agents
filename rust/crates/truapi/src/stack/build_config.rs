//! Host build configs: `*.build.json` files, each beside its stack's descriptor
//! copy. [`BuildConfig::parse`] reads one.

use std::collections::BTreeMap;

use serde::{Deserialize, de::IgnoredAny};
use trinity_stack::Pointer;

use super::{ReservedValuesPolicy, StackError};

/// The format version this core reads.
const VERSION: u32 = 1;

/// A host build config.
///
/// It holds the link of the stack the build runs, the build's policy on
/// reserved values, whether it accepts imported stacks, and the
/// [`PaymentAssetIds`].
///
/// Its `name` is lowercase letters, digits and hyphens, starting with a letter
/// or digit, so [`Self::descriptor_file_name`] is a bare file name that stays
/// in the config's directory. It need not equal the descriptor's `id`.
pub struct BuildConfig {
	name: String,
	pointer: Pointer,
	reserved_values: ReservedValuesPolicy,
	accepts_imports: bool,
	payment_asset_ids: PaymentAssetIds,
}

/// The ids a build's apps keep the stack's payment asset under, by the
/// chain's role in the descriptor.
///
/// The apps keep them in their stored data. Empty without a build config, as
/// for a stack a tool runs from its link.
#[derive(Clone, Default)]
pub struct PaymentAssetIds {
	by_role: BTreeMap<String, u32>,
}

impl PaymentAssetIds {
	/// The `assetId` the apps keep a chain's native token under, which
	/// `paymentAssetIds` may not give the payment asset.
	pub const NATIVE_ASSET_ID: u32 = 0;

	/// The ids in `by_role`, the config's `paymentAssetIds`.
	///
	/// Fails with [`BuildConfigError::NativeAssetId`] when it gives a chain
	/// [`Self::NATIVE_ASSET_ID`].
	pub fn try_new(by_role: BTreeMap<String, u32>) -> Result<Self, BuildConfigError> {
		let native = by_role.iter().find(|(_, id)| **id == Self::NATIVE_ASSET_ID);
		if let Some((role, _)) = native {
			return Err(BuildConfigError::NativeAssetId { role: role.clone() });
		}
		Ok(Self { by_role })
	}

	/// The ids by the chain's role.
	///
	/// None of them is [`Self::NATIVE_ASSET_ID`].
	/// [`PaymentAsset::of_stack`](super::PaymentAsset::of_stack) needs the one
	/// for the chain that runs Coinage and reads no other.
	pub fn by_role(&self) -> &BTreeMap<String, u32> {
		&self.by_role
	}
}

/// Why a build config was refused.
#[must_use]
#[derive(Debug, derive_more::Display, derive_more::Error)]
pub enum BuildConfigError {
	/// The config is not JSON, or it has a field of the wrong type, misses a
	/// required one or has one the format does not define.
	#[display("build config is malformed: {_0}")]
	Malformed(#[error(not(source))] serde_json::Error),
	/// The config is in a format version this core does not read.
	#[display("build config $v is {version}; this core reads {VERSION}")]
	UnknownVersion {
		/// The config's `$v`.
		version: u32,
	},
	/// `name` is not lowercase letters, digits and hyphens starting with a
	/// letter or digit.
	#[display(
		"build config name {name:?} is not lowercase letters, digits and hyphens starting with a \
		 letter or digit"
	)]
	InvalidName {
		/// The config's `name`.
		name: String,
	},
	/// `link` is not a stack link.
	#[display("build config link is not a stack link: {_0}")]
	Link(#[error(not(source))] trinity_stack::Error),
	/// `paymentAssetIds` gives a chain's payment asset the `assetId` its
	/// native token is kept under, [`PaymentAssetIds::NATIVE_ASSET_ID`].
	#[display("paymentAssetIds gives {role} assetId 0, which its native token is kept under")]
	NativeAssetId {
		/// The role of the chain the config gives that id.
		role: String,
	},
	/// An extra genesis hash is not 32 bytes of 0x-prefixed hex.
	#[display("extra genesis hash {value} is not 32 bytes of 0x-prefixed hex")]
	InvalidGenesisHash {
		/// The entry as the config wrote it.
		value: String,
	},
}

#[derive(Deserialize)]
struct Versioned {
	#[serde(rename = "$v")]
	version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ConfigFile {
	#[serde(rename = "$v")]
	_version: IgnoredAny,
	name: String,
	link: String,
	reserved_values: ReservedValuesFile,
	#[serde(default)]
	imports: bool,
	#[serde(default)]
	payment_asset_ids: BTreeMap<String, u32>,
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
	/// The config in `json`, the bytes of a `*.build.json` file.
	///
	/// Fails with [`BuildConfigError`] when `json` is not a version 1 config:
	/// the version is checked first, so a config in a newer format is refused
	/// as one. The policy and the descriptor copy are checked when a stack is
	/// built under them, as [`Stack::bundled`](super::Stack::bundled) does.
	pub fn parse(json: &[u8]) -> Result<Self, BuildConfigError> {
		let Versioned { version } =
			serde_json::from_slice(json).map_err(BuildConfigError::Malformed)?;
		if version != VERSION {
			return Err(BuildConfigError::UnknownVersion { version });
		}
		let file: ConfigFile = serde_json::from_slice(json).map_err(BuildConfigError::Malformed)?;
		if !is_descriptor_name(&file.name) {
			return Err(BuildConfigError::InvalidName { name: file.name });
		}
		let pointer = Pointer::from_link(&file.link).map_err(BuildConfigError::Link)?;
		let payment_asset_ids = PaymentAssetIds::try_new(file.payment_asset_ids)?;
		let extra_genesis_hashes = file
			.reserved_values
			.extra_genesis_hashes
			.iter()
			.map(|hash| parse_genesis_hash(hash))
			.collect::<Result<Vec<[u8; 32]>, BuildConfigError>>()?;
		let reserved_values = ReservedValuesPolicy {
			allowed: file.reserved_values.allowed,
			extra_genesis_hashes,
			extra_tlds: file.reserved_values.extra_tlds,
		};
		Ok(Self {
			name: file.name,
			pointer,
			reserved_values,
			accepts_imports: file.imports,
			payment_asset_ids,
		})
	}

	/// The config's `name`: the file name of the descriptor copy without
	/// `.json`.
	pub fn name(&self) -> &str {
		&self.name
	}

	/// The stack's pointer, from the config's `link`.
	pub fn pointer(&self) -> &Pointer {
		&self.pointer
	}

	/// The build's policy on reserved values.
	pub fn reserved_values(&self) -> &ReservedValuesPolicy {
		&self.reserved_values
	}

	/// The pointer of the stack `link` imports.
	///
	/// `None` when there is no `link` or it names the build's own stack, by its
	/// key or, for an unsigned stack, by its URL. Every build runs its own stack,
	/// even one that does not accept imports.
	///
	/// Fails with [`StackError::Pointer`] when `link` is not a stack link, and
	/// with [`StackError::ImportsNotAccepted`] when it names another stack and
	/// the build does not accept imports.
	pub fn imported_pointer(&self, link: Option<&str>) -> Result<Option<Pointer>, StackError> {
		let pointer = self.other_stack_pointer(link)?;
		if pointer.is_some() && !self.accepts_imports {
			return Err(StackError::ImportsNotAccepted);
		}
		Ok(pointer)
	}

	/// [`Self::imported_pointer`], whether or not the build accepts imports.
	///
	/// For a host that looks for the data it kept for the stack. Fails with
	/// [`StackError::Pointer`] when `link` is not a stack link.
	pub fn other_stack_pointer(&self, link: Option<&str>) -> Result<Option<Pointer>, StackError> {
		let Some(link) = link else { return Ok(None) };
		let pointer = Pointer::from_link(link).map_err(StackError::Pointer)?;
		Ok((!pointer.same_stack(&self.pointer)).then_some(pointer))
	}

	/// The ids the build's apps keep the stack's payment asset under.
	pub fn payment_asset_ids(&self) -> &PaymentAssetIds {
		&self.payment_asset_ids
	}

	/// The file name of the stack's descriptor copy, `<name>.json`, which a
	/// build keeps beside the config.
	pub fn descriptor_file_name(&self) -> String {
		format!("{}.json", self.name)
	}
}

/// Whether `name` can name a descriptor copy. It has no dot, so no copy is
/// named like a config.
fn is_descriptor_name(name: &str) -> bool {
	let mut characters = name.chars();
	characters
		.next()
		.is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit()) &&
		characters.all(|rest| rest.is_ascii_lowercase() || rest.is_ascii_digit() || rest == '-')
}

fn parse_genesis_hash(text: &str) -> Result<[u8; 32], BuildConfigError> {
	let mut hash = [0u8; 32];
	text.strip_prefix("0x")
		.and_then(|digits| hex::decode_to_slice(digits, &mut hash).ok())
		.ok_or_else(|| BuildConfigError::InvalidGenesisHash { value: text.to_owned() })?;
	Ok(hash)
}

#[cfg(test)]
mod tests;
