//! Wallet-local identity proofs and authoritative dotNS metadata refresh.

use super::SigningHost;
use crate::{
	host_logic::{attestation, dotns_gateway},
	runtime::{AccountHolder, authority::AuthoritySession, connected_session_ui_info, device_enc_public_key, identity},
};
use serde::Serialize;
use truapi::latest::GenericError;

/// Verified metadata for the active identity account.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIdentity {
	/// Canonical lowercase 0x-prefixed 32-byte account identifier.
	pub identity_account_id: String,
	/// Lite username confirmed by direct account lookup.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub lite_username: Option<String>,
}

/// Opaque activation fence used throughout an identity backend handshake.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIdentityContext {
	/// Opaque fence that changes when the local identity activation changes.
	pub activation_id: String,
	/// Canonical lowercase hexadecimal account selected by this activation.
	pub identity_account_id: String,
}

fn error(reason: impl ToString) -> GenericError {
	GenericError { reason: reason.to_string() }
}

impl SigningHost {
	/// Capture the selected local identity and its activation fence for a backend handshake.
	pub fn local_identity_context(&self) -> Result<LocalIdentityContext, GenericError> {
		let session = self.wallet.current_session().ok_or_else(|| error("no active local identity"))?;
		let account = session.identity_account_id.ok_or_else(|| error("no active local identity"))?;
		Ok(LocalIdentityContext {
			activation_id: hex::encode(&session.validation_id),
			identity_account_id: format!("0x{}", hex::encode(account)),
		})
	}

	pub(super) fn identity_activation(&self, activation_id: &str) -> Result<AuthoritySession, GenericError> {
		let expected = hex::decode(activation_id).map_err(|_| error("invalid identity activation"))?;
		self.wallet.current_session().filter(|session| session.validation_id == expected)
			.ok_or_else(|| error("local identity activation changed"))
	}

	/// Reject work whose captured activation no longer owns the local identity.
	pub fn check_identity_activation(&self, activation_id: &str) -> Result<(), GenericError> {
		self.identity_activation(activation_id).map(drop)
	}

	/// Sign the backend challenge with the identity already selected at activation.
	pub fn local_identity_auth_proof(
		&self,
		activation_id: &str,
		challenge: &[u8],
	) -> Result<Vec<u8>, GenericError> {
		let session = self.identity_activation(activation_id)?;
		let (client_id, proof) = self.wallet.with_identity_key(&session, |_, keypair| {
			attestation::sign_backend_challenge(keypair, challenge, b"{}")
		}).map_err(error)?;
		let mut bytes = Vec::with_capacity(96);
		bytes.extend_from_slice(&client_id);
		bytes.extend_from_slice(&proof);
		Ok(bytes)
	}

	/// Build a signed Lite registration without crossing the captured activation fence.
	pub async fn local_lite_registration_body(
		&self,
		activation_id: &str,
		username_base: &str,
		verifier: [u8; 32],
	) -> Result<String, GenericError> {
		if !dotns_gateway::is_registrable_full_label(username_base) ||
			username_base.len() + 3 > dotns_gateway::MAX_BASE_LABEL_LEN
		{
			return Err(error("Lite username base must contain 6 to 29 lowercase ASCII letters"));
		}
		let session = self.identity_activation(activation_id)?;
		session.identity_account_id.ok_or_else(|| error("no active local identity"))?;
		let asset_hub = self.services.asset_hub_chain_genesis_hash();
		let people = self.services.stack().chains().people;
		let (signed_at, people_context, asset_hub_context) = futures::try_join!(
			async { identity::registration_timestamp(&self.services.chain, asset_hub).await.map_err(error) },
			self.registration_signing_context(people, "PeopleLite"),
			self.registration_signing_context(asset_hub, "DotnsGateway"),
		)?;
		let vrf = crate::runtime::vrf::load().await.map_err(error)?;
		let registration = self.wallet.with_identity_key(&session, |entropy, keypair| {
			let vrf_entropy = entropy.derive_lite_person_ring_vrf_entropy(self.services.stack().tld());
			attestation::build_lite_registration_with(
				entropy, keypair, verifier, username_base, None, signed_at,
				attestation::SigningContexts { people: people_context, asset_hub: asset_hub_context },
				vrf.member(&vrf_entropy).map_err(error)?,
				|message| {
					let signature = vrf.sign(&vrf_entropy, message).map_err(|err| err.to_string())?;
					<[u8; 64]>::try_from(signature.as_slice())
						.map_err(|_| format!("ring-VRF signature is {} bytes", signature.len()))
				},
			).map_err(error)
		}).map_err(error)??;
		Ok(registration.request_body(username_base, None, signed_at).to_string())
	}

	async fn registration_signing_context(&self, genesis: [u8; 32], pallet: &str)
		-> Result<Option<[u8; 32]>, GenericError>
	{
		let client = self.services.chain.rpc_client("Lite identity signing context", &genesis)
			.await.map_err(error)?;
		let rpc = crate::runtime::statement_allowance::rpc::RpcClient::new(subxt_rpcs::RpcClient::new(client));
		let metadata = crate::runtime::statement_allowance::fetch_metadata(&rpc).await.map_err(error)?;
		Ok(attestation::signing_context_from_constant(metadata.constant(pallet, attestation::SIGNING_CONTEXT_CONSTANT)))
	}

	/// Publish verified username metadata only while the captured activation remains current.
	pub async fn refresh_local_identity(&self, activation_id: &str) -> Result<LocalIdentity, GenericError> {
		let session = self.identity_activation(activation_id)?;
		let account = session.identity_account_id.ok_or_else(|| error("no active local identity"))?;
		let resolved = identity::lookup_local_identity(
			&self.services.chain, self.services.asset_hub_chain_genesis_hash(), account,
		).await.map_err(error)?;
		let device_public = self.wallet.device_encryption_secret().await.map_err(error)?.map(device_enc_public_key);
		let (lite_username, full_username) = resolved.map(|identity| identity.into_usernames()).unwrap_or_default();
		let info = self.wallet.set_usernames(&session, lite_username, full_username).map_err(error)?;
		self.wallet.require_current_session(&session).map_err(error)?;
		self.auth_state.connected(&connected_session_ui_info(&info, device_public));
		Ok(LocalIdentity {
			identity_account_id: format!("0x{}", hex::encode(account)),
			lite_username: info.lite_username,
		})
	}
}
