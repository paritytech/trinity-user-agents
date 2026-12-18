//! The transactions hosts build themselves, and what each carries.

use super::{
	error::ExtrinsicVersionError,
	version::{self, ExtrinsicVersion, TransactionSigning},
	well_known::{AS_COINAGE, AS_PGAS, AS_RESOURCES, RESTRICT_ORIGINS},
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

#[cfg_attr(not(target_arch = "wasm32"), uniffi::export)]
impl HostTransaction {
	/// The version this kind of transaction is built as on the runtime
	/// `metadata` describes.
	///
	/// The core's own builder picks this version for a transaction that
	/// carries this kind's extensions and, unless the kind is never signed,
	/// `VerifyMultiSignature`. A host builder that fills every other
	/// extension the way the core's does can use it. `metadata` is what
	/// `Metadata_metadata_at_version` returns, or the
	/// `RuntimeMetadataPrefixed` bytes `state_getMetadata` returns.
	///
	/// Fails with [`ExtrinsicVersionError`] when the metadata cannot be read,
	/// when no version can carry the transaction, or when only V4 can and the
	/// kind is not always signed.
	pub fn extrinsic_version(
		self,
		metadata: Vec<u8>,
	) -> Result<ExtrinsicVersion, ExtrinsicVersionError> {
		let (extensions, signing): (&[&str], _) = match self {
			Self::Coinage => (&[AS_COINAGE], TransactionSigning::Sometimes),
			Self::InstallationRegistration => (&[], TransactionSigning::Always),
			Self::PgasClaim => (&[AS_PGAS], TransactionSigning::Never),
			Self::Resources => (&[AS_RESOURCES], TransactionSigning::Never),
			Self::StatementStore => (&[AS_RESOURCES, RESTRICT_ORIGINS], TransactionSigning::Never),
			Self::PeopleDurable => (&[AS_COINAGE, AS_RESOURCES], TransactionSigning::Sometimes),
			Self::PeopleLite => (&["PeopleLiteAuth", RESTRICT_ORIGINS], TransactionSigning::Always),
		};
		version::for_metadata(&metadata, extensions, signing)
	}
}
