//! [`ProductCallPolicy`]: builds and signs every attempt of a call a product
//! handed over, under the retry rules it chose.

use std::{collections::HashMap, sync::Arc};

use subxt::utils::H256;
use tracing::{debug, info};

use super::{
	params::{ProductCallOriginParams, ProductCallParams},
	signer::ProductSigner,
};
use crate::{
	chain::{DecodedCall, ExtrinsicBuildError, ExtrinsicService, MortalExtrinsic},
	durable::{
		DeferredDurableTx, DurableTxEntry, DurableTxId, GiveUpReason, PolicyError, PolicyParams,
		Preparation, SubmissionPolicy, VerdictFailureKind, WaitCondition,
	},
	host_internal::extrinsic::Sr25519Signer,
	runtime::AuthorityError,
	unix_time,
};

/// Builds the calls of one chain's product domain.
pub struct ProductCallPolicy {
	genesis: H256,
	signer: Arc<dyn ProductSigner>,
	extrinsics: Arc<ExtrinsicService>,
}

/// Why no attempt of a call is built now.
enum NoAttempt {
	/// No attempt will be built, so the call fails as abandoned.
	GiveUp,
	/// No attempt can be built yet, so the call waits and the engine asks
	/// again later.
	AskLater,
}

impl ProductCallPolicy {
	/// A policy for the chain `genesis`, signing with `signer` and building
	/// with `extrinsics`.
	pub fn new(
		genesis: H256,
		signer: Arc<dyn ProductSigner>,
		extrinsics: Arc<ExtrinsicService>,
	) -> Self {
		Self { genesis, signer, extrinsics }
	}

	/// The next attempt of `call`, or why there is none, at `now` in Unix
	/// milliseconds.
	async fn next_attempt(
		&self,
		call: &DeferredDurableTx,
		now: u64,
	) -> Result<MortalExtrinsic, NoAttempt> {
		let params = ProductCallParams::try_from(&call.plan.params).map_err(|error| {
			info!(%error, id = call.id.0, "a product call's params do not decode, giving up");
			NoAttempt::GiveUp
		})?;
		refuse_exhausted_retry_limits(call, &params, now)?;
		let signer = self.registered_signer(&params.origin)?;
		self.build(&params, &signer).await
	}

	/// The signer of `origin`, while it still derives the account the call
	/// was registered with.
	fn registered_signer(
		&self,
		origin: &ProductCallOriginParams,
	) -> Result<Sr25519Signer, NoAttempt> {
		use subxt::tx::Signer;

		let ProductCallOriginParams::ProductAccount { requested, resolved_at_registration } =
			origin;
		let signer = self.signer.product_signer(requested).map_err(signer_failure)?;
		if signer.account_id() != *resolved_at_registration {
			info!("a product call's origin no longer derives its registered account, giving up");
			return Err(NoAttempt::GiveUp);
		}
		Ok(signer)
	}

	async fn build(
		&self,
		params: &ProductCallParams,
		signer: &Sr25519Signer,
	) -> Result<MortalExtrinsic, NoAttempt> {
		let call = self.decode_call(&params.call_data).await?;
		self.extrinsics
			.build_mortal_extrinsic(self.genesis)
			.with_decoded_call(call)
			.with_origin(signer)
			.build()
			.await
			.map_err(build_failure)
	}

	/// `call_data` decoded against the metadata the attempt is built with.
	/// A call that no longer decodes, such as after a runtime upgrade,
	/// never will.
	async fn decode_call(&self, call_data: &[u8]) -> Result<DecodedCall, NoAttempt> {
		let metadata = self.extrinsics.build_metadata(self.genesis).await.map_err(build_failure)?;
		DecodedCall::decode(&metadata, call_data).map_err(|error| {
			info!(%error, "a product call no longer decodes, giving up");
			NoAttempt::GiveUp
		})
	}
}

/// Refuses a call whose attempts or deadline ran out. Every attempt is a
/// build, so the first one is attempt 0 and the last retry is
/// `max_retries`.
fn refuse_exhausted_retry_limits(
	call: &DeferredDurableTx,
	params: &ProductCallParams,
	now: u64,
) -> Result<(), NoAttempt> {
	let attempts_spent = call.attempts > u32::from(params.max_retries);
	let deadline_passed = params.deadline.is_some_and(|deadline| now > deadline);
	if attempts_spent || deadline_passed {
		info!(id = call.id.0, attempts_spent, deadline_passed, "a product call ran out, giving up");
		return Err(NoAttempt::GiveUp);
	}
	Ok(())
}

/// A dropped signer may come back with the next process, and the engine
/// starts before the session does, so neither ends the call. A session of
/// another wallet ends it at the account check. Any other error means no key
/// signs the call again.
fn signer_failure(error: AuthorityError) -> NoAttempt {
	match error {
		AuthorityError::Unavailable { .. } | AuthorityError::Disconnected => {
			debug!(%error, "no product signer yet, asking later");
			NoAttempt::AskLater
		},
		AuthorityError::Rejected |
		AuthorityError::ConfirmationFailed(_) |
		AuthorityError::Cancelled(_) |
		AuthorityError::ChainUnavailable { .. } |
		AuthorityError::NotSupported { .. } |
		AuthorityError::Unknown { .. } => {
			info!(%error, "no product signer, giving up");
			NoAttempt::GiveUp
		},
	}
}

/// A chain or host read may succeed later, so the engine asks again. Any
/// other build error, such as a call the runtime at birth no longer has,
/// gives the call up.
fn build_failure(error: ExtrinsicBuildError) -> NoAttempt {
	match error {
		ExtrinsicBuildError::Chain(_) | ExtrinsicBuildError::HostVersions(_) => {
			debug!(%error, "a product call could not be built yet, asking later");
			NoAttempt::AskLater
		},
		ExtrinsicBuildError::NoCall |
		ExtrinsicBuildError::Call { .. } |
		ExtrinsicBuildError::Metadata(_) |
		ExtrinsicBuildError::NoPipelineDeclares { .. } |
		ExtrinsicBuildError::UnknownPipeline { .. } |
		ExtrinsicBuildError::UnsupportedVersion { .. } |
		ExtrinsicBuildError::UnsignedV4 |
		ExtrinsicBuildError::UndeclaredExtension { .. } |
		ExtrinsicBuildError::DuplicateExtension { .. } |
		ExtrinsicBuildError::SuppliedMortality |
		ExtrinsicBuildError::MissingExtension { .. } |
		ExtrinsicBuildError::ExtensionShape { .. } |
		ExtrinsicBuildError::ExtensionEncode { .. } |
		ExtrinsicBuildError::Extension { .. } |
		ExtrinsicBuildError::Mortality(_) |
		ExtrinsicBuildError::Encode(_) => {
			info!(%error, "a product call cannot be built, giving up");
			NoAttempt::GiveUp
		},
	}
}

#[async_trait::async_trait]
impl SubmissionPolicy for ProductCallPolicy {
	fn can_retry(
		&self,
		_entry: &DurableTxEntry,
		params: &PolicyParams,
		failure: VerdictFailureKind,
	) -> bool {
		let Ok(params) = ProductCallParams::try_from(params) else { return false };
		match failure {
			VerdictFailureKind::Expired => params.retry_on.expired,
			VerdictFailureKind::Rejected => params.retry_on.rejected,
			VerdictFailureKind::DispatchFailed => false,
		}
	}

	async fn prepare(
		&self,
		batch: &[DeferredDurableTx],
	) -> Result<HashMap<DurableTxId, Preparation>, PolicyError> {
		let now = unix_time::current_unix_millis();
		let mut answers = HashMap::new();
		for call in batch {
			let answer = match self.next_attempt(call, now).await {
				Ok(extrinsic) => Preparation::Ready { extrinsic, params: None },
				Err(NoAttempt::GiveUp) => Preparation::GiveUp(GiveUpReason::default()),
				Err(NoAttempt::AskLater) => Preparation::Wait(WaitCondition::AskAgain),
			};
			answers.insert(call.id, answer);
		}
		Ok(answers)
	}
}

#[cfg(test)]
mod tests;
