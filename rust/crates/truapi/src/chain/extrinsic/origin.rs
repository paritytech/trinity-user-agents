//! [`ExtrinsicOrigin`]: what authorizes an extrinsic.

use subxt::{config::substrate::SubstrateConfig, tx::Signer};

use super::{ExtrinsicBuilder, signature::SubstrateSigner};

/// What authorizes an extrinsic.
///
/// An origin sets the signer, the extensions that name the dispatch origin,
/// and any nonce those extensions require. The caller does async work, such
/// as reading a ring revision, before it builds the origin.
pub trait ExtrinsicOrigin {
	/// Sets this origin's signer, extensions and nonce on `builder`.
	fn authorize<'a>(&'a self, builder: ExtrinsicBuilder<'a>) -> ExtrinsicBuilder<'a>;
}

/// An account signs the extrinsic.
impl<S: Signer<SubstrateConfig> + Sync + 'static> ExtrinsicOrigin for S {
	fn authorize<'a>(&'a self, builder: ExtrinsicBuilder<'a>) -> ExtrinsicBuilder<'a> {
		builder.with_account_signer(self)
	}
}

/// The same as a concrete signer, for a caller that holds a trait object.
impl ExtrinsicOrigin for SubstrateSigner {
	fn authorize<'a>(&'a self, builder: ExtrinsicBuilder<'a>) -> ExtrinsicBuilder<'a> {
		builder.with_account_signer(self)
	}
}
