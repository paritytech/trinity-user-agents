//! Ring-VRF proofs a product asks for with one of its keys.

use truapi::latest::{
	ContextualAlias, HostAccountCreateProofRequest, HostAccountCreateProofResponse,
	ProductProofContext,
};

use crate::{
	host_internal::sso_messages::RingVrfError,
	host_logic::product_account::{derivation_index_bytes, product_context},
	runtime::membership::{MembershipProver, RingVrfSigner},
};

/// Ring-VRF context a product requested: its suffix selector expanded to the
/// 32-byte derivation index, so an alias and its product account share it.
pub fn context_bytes(context: &ProductProofContext) -> [u8; 32] {
	product_context(&context.product_id, &derivation_index_bytes(&context.suffix))
}

/// The proof `request` asks for, made by `signer` in the ring of the
/// request's location that holds its key.
pub async fn create_product_proof(
	membership: &MembershipProver,
	signer: &dyn RingVrfSigner,
	request: &HostAccountCreateProofRequest,
) -> Result<HostAccountCreateProofResponse, RingVrfError> {
	let ring = membership.ring_selector(&request.ring_location).await?;
	let context = context_bytes(&request.context);
	let proof = membership
		.create_ring_vrf_proof(signer, ring, &context, &request.message)
		.await?;
	let alias = proof.proof.alias.to_vec();
	Ok(HostAccountCreateProofResponse {
		proof: proof.proof.proof,
		contextual_alias: ContextualAlias { context, alias },
		ring_index: proof.ring_index,
		ring_revision: proof.ring_revision,
	})
}

#[cfg(test)]
mod tests;
