//! The personhood authorizers allowance extrinsics carry: transaction
//! extensions whose value proves ring membership over the extrinsic's
//! implication. Their values encode against the runtime's types by name.

use crate::runtime::personhood::{
	PersonhoodCollection, PersonhoodMembership, PersonhoodProofError,
};
use subxt::{ext::scale_encode::EncodeAsType, utils::H256};

use super::StatementAllowanceError;
use crate::chain::{
	ExtensionError, ExtrinsicBuildError, ExtrinsicBuilder, ExtrinsicOrigin, ExtrinsicService,
	InheritedImplication, TransactionExtension,
};

/// The core's extrinsic service and the chain an allowance extrinsic is built
/// for.
#[derive(Clone, Copy)]
pub struct ExtrinsicTarget<'a> {
	/// Builds the extrinsic.
	pub extrinsics: &'a ExtrinsicService,
	/// The chain's genesis as the host configured it.
	pub genesis: H256,
	authority: Option<&'a (dyn Fn() -> Result<(), crate::runtime::AuthorityError> + Sync)>,
}

impl<'a> ExtrinsicTarget<'a> {
	/// Build allowance extrinsics for this chain with no wallet authority fence.
	pub fn new(extrinsics: &'a ExtrinsicService, genesis: H256) -> Self {
		Self { extrinsics, genesis, authority: None }
	}

	/// Guard proof preparation and each submission attempt with the caller's authority.
	pub(crate) fn with_authority(
		mut self,
		authority: &'a (dyn Fn() -> Result<(), crate::runtime::AuthorityError> + Sync),
	) -> Self {
		self.authority = Some(authority);
		self
	}

	pub(super) fn require_submission_authority(&self) -> Result<(), StatementAllowanceError> {
		if let Some(authority) = self.authority {
			authority()?;
		}
		Ok(())
	}
}

/// A ring-VRF membership proof over an extrinsic's implication: which
/// membership proves, and for which context.
pub struct RingProof<'a> {
	/// The ring the proof is built in and the key that proves.
	pub membership: &'a PersonhoodMembership<'a>,
	/// The resource context the proof is bound to.
	pub context: [u8; 32],
}

impl RingProof<'_> {
	/// The proof over the implication's hash.
	fn prove(&self, implication: &InheritedImplication) -> Result<Vec<u8>, ExtensionError> {
		self.membership
			.create_proof(&self.context, &implication.hash())
			.map_err(ExtensionError::new)
	}
}

/// `AsResourcesInfo`: what an `AsResources` proof authorizes.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum AsResourcesInfo {
	/// A statement-store allowance: proof, ring index, revision, collection.
	RegisterStatementStoreAllowance(Vec<u8>, u32, u32, PersonhoodCollection),
	/// A long-term-storage claim: proof, ring index, revision, collection.
	ClaimLongTermStorage(Vec<u8>, u32, u32, PersonhoodCollection),
}

/// Which resource an `AsResources` proof claims.
#[derive(Clone)]
enum ResourcesClaim {
	StatementStoreAllowance,
	LongTermStorage,
}

/// The People `AsResources` authorizer.
pub struct AsResourcesExtension<'a> {
	claim: ResourcesClaim,
	proof: RingProof<'a>,
}

impl<'a> AsResourcesExtension<'a> {
	/// Authorizes a statement-store allowance registration.
	pub fn statement_store_allowance(proof: RingProof<'a>) -> Self {
		Self { claim: ResourcesClaim::StatementStoreAllowance, proof }
	}

	/// Authorizes a long-term-storage claim.
	pub fn long_term_storage(proof: RingProof<'a>) -> Self {
		Self { claim: ResourcesClaim::LongTermStorage, proof }
	}
}

impl ExtrinsicOrigin for AsResourcesExtension<'_> {
	fn authorize<'a>(&'a self, builder: ExtrinsicBuilder<'a>) -> ExtrinsicBuilder<'a> {
		builder.with_extension(self)
	}
}

impl TransactionExtension for AsResourcesExtension<'_> {
	type Implicit = ();
	type Explicit = Option<AsResourcesInfo>;

	fn name(&self) -> &str {
		"AsResources"
	}

	fn implicit(&self) {}

	fn explicit(
		&self,
		implication: &InheritedImplication,
	) -> Result<Option<AsResourcesInfo>, ExtensionError> {
		let proof = self.proof.prove(implication)?;
		let membership = self.proof.membership;
		let (ring_index, revision) = (membership.ring().ring_index, membership.ring().revision);
		let collection = membership.collection();
		let info = match self.claim {
			ResourcesClaim::StatementStoreAllowance => {
				AsResourcesInfo::RegisterStatementStoreAllowance(
					proof, ring_index, revision, collection,
				)
			},
			ResourcesClaim::LongTermStorage => {
				AsResourcesInfo::ClaimLongTermStorage(proof, ring_index, revision, collection)
			},
		};
		Ok(Some(info))
	}
}

/// `AsPgasInfo`: what an `AsPgas` proof authorizes.
#[derive(EncodeAsType)]
#[encode_as_type(crate_path = "subxt::ext::scale_encode")]
pub enum AsPgasInfo {
	/// One day's PGAS claim.
	Claim {
		/// The ring proof.
		proof: Vec<u8>,
		/// The ring the proof is built in.
		ring_index: u32,
		/// The ring root revision the proof is built against.
		revision: u32,
		/// The collection whose ring it is.
		collection: PersonhoodCollection,
		/// The day claimed.
		day: u32,
	},
}

/// The Asset Hub `AsPgas` authorizer for one day's PGAS claim.
pub struct AsPgasExtension<'a> {
	proof: RingProof<'a>,
	day: u32,
}

impl<'a> AsPgasExtension<'a> {
	/// Authorizes a PGAS claim for `day`.
	pub fn new(proof: RingProof<'a>, day: u32) -> Self {
		Self { proof, day }
	}
}

impl ExtrinsicOrigin for AsPgasExtension<'_> {
	fn authorize<'a>(&'a self, builder: ExtrinsicBuilder<'a>) -> ExtrinsicBuilder<'a> {
		builder.with_extension(self)
	}
}

impl TransactionExtension for AsPgasExtension<'_> {
	type Implicit = ();
	type Explicit = Option<AsPgasInfo>;

	fn name(&self) -> &str {
		"AsPgas"
	}

	fn implicit(&self) {}

	fn explicit(
		&self,
		implication: &InheritedImplication,
	) -> Result<Option<AsPgasInfo>, ExtensionError> {
		let membership = self.proof.membership;
		Ok(Some(AsPgasInfo::Claim {
			proof: self.proof.prove(implication)?,
			ring_index: membership.ring().ring_index,
			revision: membership.ring().revision,
			collection: membership.collection(),
			day: self.day,
		}))
	}
}

impl From<ExtrinsicBuildError> for StatementAllowanceError {
	/// The authorizer's own error when its proof failed, else the build error.
	fn from(error: ExtrinsicBuildError) -> Self {
		let ExtrinsicBuildError::Extension { extension, source } = error else {
			return Self::Extrinsic(error);
		};
		match source.downcast::<PersonhoodProofError>() {
			Ok(proof_failure) => proof_failure.into(),
			Err(source) => Self::Extrinsic(ExtrinsicBuildError::Extension { extension, source }),
		}
	}
}

#[cfg(test)]
mod tests;
