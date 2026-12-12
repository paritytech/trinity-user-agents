//! The transactions hosts build themselves, and what each carries.

use super::{
	error::ExtrinsicVersionError,
	version::{self, ExtrinsicVersion, TransactionSigning},
};

/// A kind of transaction a host builds with its own builder.
///
/// Each kind names the extensions its transactions cannot go without apart
/// from the signature, such as their origin's authorizer, and whether they
/// are signed. Hosts name the kind, so every host asks for a version with the
/// same extensions.
#[derive(Clone, Copy)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum HostTransaction {
	/// Coinage on People: an `AsCoinage` origin. Most calls are also signed;
	/// unloading a token is not.
	Coinage,
	/// Installation registration on Asset Hub, signed by the data store
	/// account.
	InstallationRegistration,
	/// PGAS claims on Asset Hub: an `AsPgas` origin.
	PgasClaim,
	/// Bulletin storage and notification slots on People: an `AsResources`
	/// origin.
	Resources,
	/// Statement store slots on People: an `AsResources` origin, which
	/// `RestrictOrigins` restricts when a slot changes holder.
	StatementStore,
	/// Durable transactions on People: Coinage's and the notification slots'.
	PeopleDurable,
	/// A lite person's signed transactions on People: a `PeopleLiteAuth`
	/// origin, which `RestrictOrigins` restricts.
	PeopleLite,
}

impl HostTransaction {
	/// The version this kind of transaction is built as on the runtime
	/// `metadata` describes.
	///
	/// The core's own builder picks this version for a transaction that
	/// carries this kind's extensions and, unless the kind is never signed,
	/// `VerifyMultiSignature`. A host builder that fills every other
	/// extension the way the core's does can use it. Only a kind that is
	/// always signed takes V4, because an unsigned V4 transaction reaches
	/// the chain with no origin. `metadata` is what
	/// `Metadata_metadata_at_version` returns, or the
	/// `RuntimeMetadataPrefixed` bytes `state_getMetadata` returns.
	///
	/// Fails with [`ExtrinsicVersionError::Metadata`] when the bytes are
	/// runtime metadata in neither form or do not list their pipelines, with
	/// [`ExtrinsicVersionError::UnknownPipeline`] when they list one they do
	/// not describe, and with [`ExtrinsicVersionError::NoFitVersion`] when no
	/// version can carry the transaction. When only V4 can and the kind is not
	/// always signed, it fails with [`ExtrinsicVersionError::UnsignedV4`].
	pub fn extrinsic_version(
		self,
		metadata: &[u8],
	) -> Result<ExtrinsicVersion, ExtrinsicVersionError> {
		let (extensions, signing): (&[&str], _) = match self {
			Self::Coinage => (&["AsCoinage"], TransactionSigning::Sometimes),
			Self::InstallationRegistration => (&[], TransactionSigning::Always),
			Self::PgasClaim => (&["AsPgas"], TransactionSigning::Never),
			Self::Resources => (&["AsResources"], TransactionSigning::Never),
			Self::StatementStore => {
				(&["AsResources", "RestrictOrigins"], TransactionSigning::Never)
			},
			Self::PeopleDurable => (&["AsCoinage", "AsResources"], TransactionSigning::Sometimes),
			Self::PeopleLite => {
				(&["PeopleLiteAuth", "RestrictOrigins"], TransactionSigning::Always)
			},
		};
		version::for_metadata(metadata, extensions, signing)
	}
}
