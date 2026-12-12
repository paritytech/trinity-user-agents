//! Which extrinsic format and extension pipeline a build uses.

use subxt::{
	Metadata,
	ext::frame_decode::extrinsics::{
		ExtrinsicExtensionInfo, ExtrinsicExtensionInfoArg, ExtrinsicTypeInfo,
	},
};

use super::{
	error::{ExtrinsicVersionError, UnfitVersion},
	well_known::{VERIFY_MULTI_SIGNATURE, default_values, well_known_extension},
};

/// The extrinsic format and, for V5, the extension pipeline it uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum ExtrinsicVersion {
	/// A V4 signed extrinsic. It always uses extension pipeline 0.
	V4,
	/// A V5 general extrinsic using the given extension pipeline.
	V5 {
		/// The pipeline's number in metadata.
		extension_version: u8,
	},
}

/// Whether the transactions a host builds for one purpose are signed.
///
/// A signed V5 transaction carries `VerifyMultiSignature`, and a V4 one has
/// no origin but the signature in its preamble, so this decides which
/// versions can carry them.
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum TransactionSigning {
	/// Every transaction is signed.
	Always,
	/// No transaction is signed. Another extension, such as an authorizer,
	/// gives each its origin.
	Never,
	/// Some transactions are signed and the others are not.
	Sometimes,
}

impl ExtrinsicVersion {
	/// The extension pipeline this version encodes with.
	pub fn extension_version(self) -> u8 {
		match self {
			Self::V4 => 0,
			Self::V5 { extension_version } => extension_version,
		}
	}

	/// The version for a transaction a host builds itself on the runtime
	/// `metadata` describes. `extensions` names the ones the transaction
	/// cannot go without apart from its signature, such as its origin's
	/// authorizer, and leaves `VerifyMultiSignature` to `signing`.
	///
	/// It is the version the core's own builder picks for `extensions` and,
	/// unless `signing` is [`TransactionSigning::Never`],
	/// `VerifyMultiSignature`, so it fits a builder that fills every other
	/// extension the way the core's does. Only [`TransactionSigning::Always`]
	/// takes V4, since an unsigned V4 transaction would reach the chain with no
	/// origin.
	///
	/// `metadata` is what `Metadata_metadata_at_version` returns, or the
	/// `RuntimeMetadataPrefixed` bytes `state_getMetadata` returns.
	///
	/// Fails with [`ExtrinsicVersionError::Metadata`] when the bytes are
	/// runtime metadata in neither form or do not list their pipelines, with
	/// [`ExtrinsicVersionError::UnknownPipeline`] when they list one they do
	/// not describe, and with [`ExtrinsicVersionError::NoFitVersion`] when no
	/// version can carry the transaction. When only V4 can and the transaction
	/// is not always signed, it fails with
	/// [`ExtrinsicVersionError::UnsignedV4`].
	pub fn for_metadata(
		metadata: &[u8],
		extensions: &[&str],
		signing: TransactionSigning,
	) -> Result<Self, ExtrinsicVersionError> {
		let metadata = decode_runtime_metadata(metadata)?;
		let mut supplied = extensions.to_vec();
		match signing {
			TransactionSigning::Always | TransactionSigning::Sometimes => {
				supplied.push(VERIFY_MULTI_SIGNATURE)
			},
			TransactionSigning::Never => {},
		}
		let version = choose_extrinsic_version(None, &supplied, &metadata)?;
		if version == Self::V4 && !matches!(signing, TransactionSigning::Always) {
			return Err(ExtrinsicVersionError::UnsignedV4);
		}
		Ok(version)
	}
}

/// The version a build that carries the `supplied` extensions uses: the
/// caller's pin if there is one, else the newest version the runtime accepts
/// that can carry the build. A signed build supplies `VerifyMultiSignature`.
///
/// V5 pipelines are tried from the highest number down, then V4. A version
/// can carry the build when its pipeline lists every supplied extension and
/// has a value for each one it lists that was not supplied: a well-known
/// value, or the defaults of its value types. V4 carries the signature in its
/// preamble, so its pipeline need not list `VerifyMultiSignature`. An
/// unsigned build that only V4 can carry gets V4 here and fails when encoded,
/// with [`ExtrinsicVersionError::UnsignedV4`].
///
/// Fails with [`ExtrinsicVersionError::NoFitVersion`], naming why each
/// version was passed over, when none can carry the build. Fails with
/// [`ExtrinsicVersionError::Metadata`] or
/// [`ExtrinsicVersionError::UnknownPipeline`] when the metadata does not list
/// or describe its pipelines.
pub fn choose_extrinsic_version(
	pinned: Option<ExtrinsicVersion>,
	supplied: &[&str],
	metadata: &Metadata,
) -> Result<ExtrinsicVersion, ExtrinsicVersionError> {
	if let Some(version) = pinned {
		return Ok(version);
	}
	let mut tried = Vec::new();
	for version in versions_newest_first(metadata)? {
		match unfit(version, supplied, metadata)? {
			None => return Ok(version),
			Some(unfit) => tried.push(unfit),
		}
	}
	Err(ExtrinsicVersionError::NoFitVersion { tried })
}

/// Runtime metadata from either form [`ExtrinsicVersion::for_metadata`]
/// takes.
fn decode_runtime_metadata(bytes: &[u8]) -> Result<Metadata, ExtrinsicVersionError> {
	let unreadable = |reason: String| ExtrinsicVersionError::Metadata { reason };
	let prefixed = runtime_metadata_bytes(bytes)
		.map_err(|error| unreadable(error.to_string()))?
		.ok_or_else(|| unreadable("the runtime has no metadata at that version".to_string()))?;
	Metadata::decode_from(&prefixed[..]).map_err(|error| unreadable(error.to_string()))
}

/// The `RuntimeMetadataPrefixed` bytes inside runtime metadata in either form.
///
/// `metadata` is either those bytes, which start with the `meta` magic, or
/// the `Option<OpaqueMetadata>` that `Metadata_metadata_at_version` returns,
/// which never starts with it. Returns `None` when the runtime has no
/// metadata at the version asked for, and fails when the bytes are in
/// neither form.
pub fn runtime_metadata_bytes(
	metadata: &[u8],
) -> Result<Option<Vec<u8>>, parity_scale_codec::Error> {
	use parity_scale_codec::Decode;

	if metadata.starts_with(METADATA_MAGIC) {
		return Ok(Some(metadata.to_vec()));
	}
	Option::decode(&mut &metadata[..])
}

/// The first bytes of `RuntimeMetadataPrefixed`: `meta` in ASCII.
const METADATA_MAGIC: &[u8] = b"meta";

/// The versions the runtime accepts, V5 pipelines from the highest number
/// down, then V4.
fn versions_newest_first(
	metadata: &Metadata,
) -> Result<Vec<ExtrinsicVersion>, ExtrinsicVersionError> {
	let formats = metadata.extrinsic().supported_versions();
	let mut versions = Vec::new();
	if formats.contains(&5) {
		let mut pipelines: Vec<u8> = metadata
			.extrinsic_extension_version_info()
			.map_err(|error| ExtrinsicVersionError::Metadata { reason: error.to_string() })?
			.collect();
		pipelines.sort_unstable_by(|left, right| right.cmp(left));
		versions.extend(
			pipelines
				.into_iter()
				.map(|extension_version| ExtrinsicVersion::V5 { extension_version }),
		);
	}
	if formats.contains(&4) {
		versions.push(ExtrinsicVersion::V4);
	}
	Ok(versions)
}

/// Why `version` cannot carry the build, or `None` when it can.
fn unfit(
	version: ExtrinsicVersion,
	supplied: &[&str],
	metadata: &Metadata,
) -> Result<Option<UnfitVersion>, ExtrinsicVersionError> {
	let pipeline = extension_info(metadata, version.extension_version())?;
	let carried: Vec<&str> = supplied
		.iter()
		.copied()
		.filter(|name| version != ExtrinsicVersion::V4 || *name != VERIFY_MULTI_SIGNATURE)
		.collect();
	let undeclared: Vec<String> = carried
		.iter()
		.filter(|name| !pipeline.extension_ids.iter().any(|declared| declared.name == **name))
		.map(|name| name.to_string())
		.collect();
	let missing: Vec<String> = pipeline
		.extension_ids
		.iter()
		.filter(|declared| !carried.contains(&&*declared.name))
		.filter(|declared| !has_unset_value(declared, metadata))
		.map(|declared| declared.name.to_string())
		.collect();
	if undeclared.is_empty() && missing.is_empty() {
		return Ok(None);
	}
	Ok(Some(UnfitVersion { version, undeclared, missing }))
}

/// Whether the builder fills `declared` when the caller leaves it unset: with
/// its well-known value, or else with the defaults of its value types.
fn has_unset_value(declared: &ExtrinsicExtensionInfoArg<'_, u32>, metadata: &Metadata) -> bool {
	well_known_extension(&declared.name).is_some() ||
		default_values(declared, metadata.types()).is_some()
}

/// Pipeline `extension_version`, with each extension's name and value types.
///
/// Fails with [`ExtrinsicVersionError::UnknownPipeline`] when the metadata
/// has no pipeline `extension_version`.
pub fn extension_info(
	metadata: &Metadata,
	extension_version: u8,
) -> Result<ExtrinsicExtensionInfo<'_, u32>, ExtrinsicVersionError> {
	metadata.extrinsic_extension_info(Some(extension_version)).map_err(|error| {
		ExtrinsicVersionError::UnknownPipeline { extension_version, reason: error.to_string() }
	})
}

/// The names of pipeline `extension_version`'s extensions, in order.
pub fn pipeline_names(
	metadata: &Metadata,
	extension_version: u8,
) -> Result<Vec<String>, ExtrinsicVersionError> {
	let pipeline = extension_info(metadata, extension_version)?;
	Ok(pipeline
		.extension_ids
		.into_iter()
		.map(|declared| declared.name.into_owned())
		.collect())
}
