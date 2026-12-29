//! Building extrinsics for the chains the core talks to.
//!
//! A caller names the call and the extensions it cares about. The builder
//! fills every other extension of the runtime's pipeline, computes each
//! extension's explicit value from the bytes of the extensions after it, and
//! signs. The extrinsic version is the newest the runtime's metadata offers
//! that can carry the build. [`ExtrinsicService`] reads the chain for each
//! build; submitting the result is the caller's job.

mod builder;
mod call;
mod decode;
mod decoded_call;
mod error;
mod extension;
mod host_transaction;
mod origin;
mod service;
mod signature;
mod version;
mod well_known;

#[cfg(test)]
mod tests;

pub use builder::{DEFAULT_MORTALITY_PERIOD, ExtrinsicBuilder};
pub use call::PreencodedCallArgs;
pub use decode::IntoMortalError;
pub use decoded_call::{CallDecodeError, DecodedCall};
pub use error::{ExtrinsicBuildError, ExtrinsicVersionError, UnfitVersion};
pub use extension::{ExtensionError, InheritedImplication, TransactionExtension};
pub use host_transaction::HostTransaction;
pub use origin::ExtrinsicOrigin;
pub use service::{ExtrinsicService, ExtrinsicServiceDeps};
pub use signature::SubstrateSigner;
pub use version::{ExtrinsicVersion, runtime_metadata_bytes};
pub use well_known::{AS_PGAS, AS_RESOURCES};
