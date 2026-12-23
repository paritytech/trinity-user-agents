//! Host build configs: the stack a host build runs, the build's policy on
//! reserved values, whether it accepts imported stacks and the ids its apps
//! keep the stack's chains and payment asset under, in a `*.build.json` file
//! with the stack's descriptor copy beside it.
//! [`BuildConfig::parse`] reads one.

use std::collections::BTreeMap;

use serde::{Deserialize, de::IgnoredAny};
use trinity_stack::Pointer;

use super::{ReservedValuesPolicy, StackError, stack_storage_name};

/// The format version this core reads.
const VERSION: u32 = 1;

/// A host build config: the stack the build runs, by its link and the file
/// name of its descriptor copy, the build's policy on reserved values,
/// whether it accepts imported stacks, and the [`AppIds`] its apps keep the
/// stack's chains and payment asset under.
///
/// Its `name` is lowercase letters, digits and hyphens, starting with a letter
/// or digit, so [`Self::descriptor_file_name`] is a bare file name that stays
/// in the config's directory. It need not equal the descriptor's `id`.
pub struct BuildConfig {
	name: String,
	pointer: Pointer,
	reserved_values: ReservedValuesPolicy,
	accepts_imports: bool,
	app_ids: AppIds,
}

/// The ids a build's apps keep the stack's chains and payment asset under, by
/// the chain's role in the descriptor.
///
/// The apps keep them in their stored data. Empty without a build config, as
/// for a stack a tool runs from its link.
#[derive(Clone, Default)]
pub struct AppIds {
	chains: BTreeMap<String, String>,
	payment_asset: BTreeMap<String, u32>,
	/// Whether the stack is one a person imported, whose chains
	/// [`Self::chain_id`] keeps under names safe in a file name.
	imported: bool,
}

impl AppIds {
	/// The `assetId` the apps keep a chain's native token under, which
	/// `paymentAssetIds` may not give the payment asset.
	pub const NATIVE_ASSET_ID: u32 = 0;

	/// The chain ids `chains` and the payment asset ids `payment_asset`
	/// give, by role.
	///
	/// Fails with [`BuildConfigError::SharedChainId`] when two roles in
	/// `chains` share an id, and with [`BuildConfigError::NativeAssetId`]
	/// when `payment_asset` gives a chain [`Self::NATIVE_ASSET_ID`].
	pub fn try_new(
		chains: BTreeMap<String, String>,
		payment_asset: BTreeMap<String, u32>,
	) -> Result<Self, BuildConfigError> {
		let mut roles_by_id: BTreeMap<&str, &str> = BTreeMap::new();
		for (role, id) in &chains {
			if let Some(first_role) = roles_by_id.insert(id, role) {
				return Err(BuildConfigError::SharedChainId {
					id: id.clone(),
					roles: [first_role.to_owned(), role.clone()],
				});
			}
		}
		let native = payment_asset.iter().find(|(_, id)| **id == Self::NATIVE_ASSET_ID);
		if let Some((role, _)) = native {
			return Err(BuildConfigError::NativeAssetId { role: role.clone() });
		}
		Ok(Self { chains, payment_asset, imported: false })
	}

	/// These ids, for a stack a person imported.
	///
	/// The payment asset keeps the ids [`Self::payment_asset`] gives. No chain
	/// is listed, so none shares an id with the bundled stack's, and every
	/// chain's id is safe as a file name, since an unsigned stack's id is its
	/// URL. The apps put chain ids into file names.
	#[must_use]
	pub fn for_imports(&self) -> Self {
		Self { chains: BTreeMap::new(), payment_asset: self.payment_asset.clone(), imported: true }
	}

	/// The id the chain in `role` of the stack `stack_id` is kept under: the
	/// one [`Self::chains`] gives the role, or else `<stack id>/<role>`. For a
	/// stack a person imported it is the [`stack_storage_name`] of the stack
	/// id, a NUL and the role. A stack id is a key or a normalised URL and
	/// never holds a NUL, so no two roles or imported stacks share one.
	pub fn chain_id(&self, stack_id: &str, role: &str) -> String {
		if let Some(listed) = self.chains.get(role) {
			return listed.clone();
		}
		if self.imported {
			stack_storage_name(&format!("{stack_id}\0{role}"))
		} else {
			format!("{stack_id}/{role}")
		}
	}

	/// Chain ids, from the config's `chainIds`, no two of them the same. A
	/// chain whose role is not listed gets an id of its own, as
	/// [`Self::chain_id`] says.
	pub fn chains(&self) -> &BTreeMap<String, String> {
		&self.chains
	}

	/// The `assetId` the apps keep the payment asset under on a chain, from
	/// the config's `paymentAssetIds`. None of them is
	/// [`Self::NATIVE_ASSET_ID`].
	/// [`PaymentAsset::of_stack`](super::PaymentAsset::of_stack) needs the one
	/// for the chain that runs Coinage and reads no other.
	pub fn payment_asset(&self) -> &BTreeMap<String, u32> {
		&self.payment_asset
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
	/// `chainIds` gives two roles the same id, so the apps would keep two
	/// chains under one id.
	#[display("chainIds gives {} and {} the same id {id}", roles[0], roles[1])]
	SharedChainId {
		/// The id.
		id: String,
		/// Two of the roles the config gives it.
		roles: [String; 2],
	},
	/// `paymentAssetIds` gives a chain's payment asset the `assetId` its
	/// native token is kept under, [`AppIds::NATIVE_ASSET_ID`].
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
	chain_ids: BTreeMap<String, String>,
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
		let app_ids = AppIds::try_new(file.chain_ids, file.payment_asset_ids)?;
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
			app_ids,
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

	/// The pointer of the imported stack a host runs when `link` is the one it
	/// was given.
	///
	/// `None` when it runs the build's own stack: with no `link`, or with one
	/// that names that stack by its key or, for an unsigned stack, by its URL.
	/// Such a link opens the bundled stack in every build, whether or not it
	/// accepts imports.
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

	/// [`Self::imported_pointer`], whether or not the build accepts imports,
	/// for a host that looks for the data it kept for the stack.
	///
	/// Fails with [`StackError::Pointer`] when `link` is not a stack link.
	pub fn other_stack_pointer(&self, link: Option<&str>) -> Result<Option<Pointer>, StackError> {
		let Some(link) = link else { return Ok(None) };
		let pointer = Pointer::from_link(link).map_err(StackError::Pointer)?;
		Ok((!pointer.same_stack(&self.pointer)).then_some(pointer))
	}

	/// The ids the build's apps keep the stack's chains and payment asset
	/// under.
	pub fn app_ids(&self) -> &AppIds {
		&self.app_ids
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
