//! Why an extrinsic could not be built.

use super::{ExtensionError, ExtrinsicVersion};
use crate::{chain::MortalityError, chain_runtime::RuntimeFailure};

/// Why an extrinsic could not be built.
#[derive(Debug, thiserror::Error)]
pub enum ExtrinsicBuildError {
	/// The chain could not be read.
	#[error(transparent)]
	Chain(#[from] RuntimeFailure),
	/// The builder was given no call.
	#[error(
		"no call was given, expected one call through with_call, with_call_args or with_decoded_call"
	)]
	NoCall,
	/// A call could not be encoded against the runtime's metadata.
	#[error("call {pallet}.{call} does not encode against metadata: {reason}")]
	Call {
		/// Pallet name.
		pallet: String,
		/// Call name.
		call: String,
		/// The encoder's message.
		reason: String,
	},
	/// The metadata could not answer a question the build needs.
	#[error("metadata: {0}")]
	Metadata(String),
	/// No extension pipeline declares the extension the caller pinned to.
	#[error(
		"no extension pipeline declares {extension}, expected at least one V5 pipeline listing it"
	)]
	NoPipelineDeclares {
		/// The extension name.
		extension: String,
	},
	/// The runtime does not accept the chosen extrinsic format.
	#[error("the runtime accepts extrinsic versions {supported:?}, not {version:?}")]
	UnsupportedVersion {
		/// The chosen version.
		version: ExtrinsicVersion,
		/// The extrinsic format versions the runtime accepts.
		supported: Vec<u8>,
	},
	/// The build gets no extrinsic version that can carry it.
	#[error(transparent)]
	Version(#[from] ExtrinsicVersionError),
	/// The caller supplied an extension the chosen pipeline does not list.
	#[error(
		"extension pipeline {extension_version} does not list {extension}; it lists {declared:?}"
	)]
	UndeclaredExtension {
		/// The extension name.
		extension: String,
		/// The pipeline number.
		extension_version: u8,
		/// The extensions the pipeline lists.
		declared: Vec<String>,
	},
	/// The caller supplied the same extension twice.
	#[error("extension {extension} was supplied more than once, expected it once")]
	DuplicateExtension {
		/// The extension name.
		extension: String,
	},
	/// The caller supplied `CheckMortality`, whose era the builder sets so
	/// the extrinsic's mortality is the one it signed.
	#[error(
		"CheckMortality was supplied, expected the era to be set through with_mortality_period"
	)]
	SuppliedMortality,
	/// An extension the pipeline requires has no value and no default.
	#[error(
		"extension {extension} has no value, expected the caller to supply it because its type is neither empty nor an Option"
	)]
	MissingExtension {
		/// The extension name.
		extension: String,
	},
	/// An extension value does not match its metadata type.
	#[error("{extension} {value} value 0x{bytes} does not match its metadata type: {reason}")]
	ExtensionShape {
		/// The extension name.
		extension: String,
		/// `explicit` or `implicit`.
		value: &'static str,
		/// The bytes, hex encoded.
		bytes: String,
		/// The decoder's message.
		reason: String,
	},
	/// A supplied extension's value does not encode as its metadata type.
	#[error("{extension} {value} value does not encode as metadata type {type_id}: {reason}")]
	ExtensionEncode {
		/// The extension name.
		extension: String,
		/// `explicit` or `implicit`.
		value: &'static str,
		/// The metadata type it was encoded against.
		type_id: u32,
		/// The encoder's message.
		reason: String,
	},
	/// A supplied extension failed to produce its explicit value.
	#[error("extension {extension} failed: {source}")]
	Extension {
		/// The extension name.
		extension: String,
		/// What the extension reported.
		#[source]
		source: ExtensionError,
	},
	/// The birth block and period do not form a mortal era.
	#[error(transparent)]
	Mortality(#[from] MortalityError),
	/// frame-decode could not encode the assembled parts.
	#[error("encoding the extrinsic failed: {0}")]
	Encode(String),
}

/// Why a version cannot carry a build.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct UnfitVersion {
	/// The version tried.
	pub version: ExtrinsicVersion,
	/// Supplied extensions its pipeline does not list.
	pub undeclared: Vec<String>,
	/// Extensions its pipeline lists that nothing fills: none was supplied,
	/// none has a well-known value, and one of its value types has no default.
	pub missing: Vec<String>,
}

/// Why a transaction gets no extrinsic version that can carry it.
#[derive(Debug, PartialEq, thiserror::Error)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
#[must_use]
pub enum ExtrinsicVersionError {
	/// The runtime has no metadata at the version asked for, the bytes do not
	/// decode as runtime metadata, or the metadata does not list its extension
	/// pipelines.
	#[error("unreadable runtime metadata: {reason}")]
	Metadata {
		/// Why the metadata cannot be read.
		reason: String,
	},
	/// The chosen pipeline is not in metadata.
	#[error("extension pipeline {extension_version} is not declared: {reason}")]
	UnknownPipeline {
		/// The pipeline number.
		extension_version: u8,
		/// The metadata's message.
		reason: String,
	},
	/// No version the runtime accepts can carry the transaction.
	#[error(
		"no extrinsic version the runtime accepts can carry this transaction, expected a pipeline that lists every supplied extension and has a value for the rest; tried {tried:?}"
	)]
	NoFitVersion {
		/// Why each version was passed over, newest first.
		tried: Vec<UnfitVersion>,
	},
	/// The transaction would be V4, pinned or as the only version that can
	/// carry it, and is not always signed. A V4 transaction has no origin but
	/// its signature.
	#[error(
		"a V4 transaction needs a signature and this one is not always signed, expected it signed or a V5 version that can carry it"
	)]
	UnsignedV4,
}
