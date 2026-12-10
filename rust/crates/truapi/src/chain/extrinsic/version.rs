//! Which extrinsic format and extension pipeline a build uses.

use subxt::{
	Metadata,
	ext::frame_decode::extrinsics::{
		ExtrinsicExtensionInfo, ExtrinsicExtensionInfoArg, ExtrinsicTypeInfo,
	},
};

use super::{
	error::{ExtrinsicBuildError, UnfitVersion},
	extension::SuppliedExtension,
	well_known::{ChainValues, VERIFY_MULTI_SIGNATURE, default_values, well_known_extension},
};

/// The extrinsic format and, for V5, the extension pipeline it uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtrinsicVersion {
	/// A V4 signed extrinsic. It always uses extension pipeline 0.
	V4,
	/// A V5 general extrinsic using the given extension pipeline.
	V5 {
		/// The pipeline's number in metadata.
		extension_version: u8,
	},
}

impl ExtrinsicVersion {
	/// The extension pipeline this version encodes with.
	pub fn extension_version(self) -> u8 {
		match self {
			Self::V4 => 0,
			Self::V5 { extension_version } => extension_version,
		}
	}
}

/// The version a build uses: the caller's pin if there is one, else the
/// newest version the runtime accepts that can carry the build.
///
/// V5 pipelines are tried from the highest number down, then V4. A version
/// can carry the build when its pipeline lists every supplied extension and
/// has a value for each one it lists that was not supplied: a well-known
/// value, or the defaults of its value types. V4 carries the signature in its
/// preamble, so its pipeline need not list `VerifyMultiSignature`. An
/// unsigned build that only V4 can carry gets V4 here and fails when encoded,
/// with [`ExtrinsicBuildError::UnsignedV4`].
///
/// Fails with [`ExtrinsicBuildError::NoFitVersion`], naming why each version
/// was passed over, when none can carry the build.
pub fn choose_extrinsic_version(
	pinned: Option<ExtrinsicVersion>,
	supplied: &[SuppliedExtension<'_>],
	chain: &ChainValues,
	metadata: &Metadata,
) -> Result<ExtrinsicVersion, ExtrinsicBuildError> {
	if let Some(version) = pinned {
		return Ok(version);
	}
	let mut tried = Vec::new();
	for version in versions_newest_first(metadata)? {
		match unfit(version, supplied, chain, metadata)? {
			None => return Ok(version),
			Some(unfit) => tried.push(unfit),
		}
	}
	Err(ExtrinsicBuildError::NoFitVersion { tried })
}

/// The versions the runtime accepts, V5 pipelines from the highest number
/// down, then V4.
fn versions_newest_first(
	metadata: &Metadata,
) -> Result<Vec<ExtrinsicVersion>, ExtrinsicBuildError> {
	let formats = metadata.extrinsic().supported_versions();
	let mut versions = Vec::new();
	if formats.contains(&5) {
		let mut pipelines: Vec<u8> = metadata
			.extrinsic_extension_version_info()
			.map_err(|error| ExtrinsicBuildError::Metadata(error.to_string()))?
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
	supplied: &[SuppliedExtension<'_>],
	chain: &ChainValues,
	metadata: &Metadata,
) -> Result<Option<UnfitVersion>, ExtrinsicBuildError> {
	let pipeline = extension_info(metadata, version.extension_version())?;
	let carried: Vec<&str> = supplied
		.iter()
		.map(|extension| extension.name())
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
		.filter(|declared| !has_unset_value(declared, chain, metadata))
		.map(|declared| declared.name.to_string())
		.collect();
	if undeclared.is_empty() && missing.is_empty() {
		return Ok(None);
	}
	Ok(Some(UnfitVersion { version, undeclared, missing }))
}

/// Whether the builder fills `declared` when the caller leaves it unset: with
/// its well-known value, or else with the defaults of its value types.
fn has_unset_value(
	declared: &ExtrinsicExtensionInfoArg<'_, u32>,
	chain: &ChainValues,
	metadata: &Metadata,
) -> bool {
	well_known_extension(&declared.name, chain).is_some() ||
		default_values(declared, metadata.types()).is_some()
}

/// Pipeline `extension_version`, with each extension's name and value types.
///
/// Fails with [`ExtrinsicBuildError::UnknownPipeline`] when the metadata has
/// no pipeline `extension_version`.
pub fn extension_info(
	metadata: &Metadata,
	extension_version: u8,
) -> Result<ExtrinsicExtensionInfo<'_, u32>, ExtrinsicBuildError> {
	metadata.extrinsic_extension_info(Some(extension_version)).map_err(|error| {
		ExtrinsicBuildError::UnknownPipeline { extension_version, reason: error.to_string() }
	})
}

/// The names of pipeline `extension_version`'s extensions, in order.
pub fn pipeline_names(
	metadata: &Metadata,
	extension_version: u8,
) -> Result<Vec<String>, ExtrinsicBuildError> {
	let pipeline = extension_info(metadata, extension_version)?;
	Ok(pipeline
		.extension_ids
		.into_iter()
		.map(|declared| declared.name.into_owned())
		.collect())
}
