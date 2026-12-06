use std::sync::{Arc, Weak};

use serde::Serialize;
use sha2::{Digest, Sha256};
use subxt_rpcs::RpcClient as SubxtRpcClient;
use zeroize::Zeroizing;

use super::{WalletAccountHolder, WalletKeys};
use crate::{
	host_logic::{
		attestation::{self, RegistrationRequest, SigningContexts},
		dotns_gateway::{MAX_BASE_LABEL_LEN, is_registrable_full_label},
		product_account::{SR25519_SIGNING_CONTEXT, index_bytes},
	},
	runtime::{
		AccountHolder,
		authority::{AuthorityError, AuthoritySession},
		statement_allowance::{
			StatementAllowance, StatementAllowanceError,
			collection::PersonhoodCollection,
			fetch_metadata_at, pgas, read_statement_allowance_at,
			ring::{self, RingError},
			rpc::RpcClient,
			slot::read_chain_seconds_at,
		},
		vrf,
	},
};

/// A host-only capability for the selected local activation, without key bytes.
pub struct WalletPersonhood {
	wallet: Weak<WalletAccountHolder>,
	session: AuthoritySession,
}

/// Read-only People and Asset Hub observations. Each has its own finalized block.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WalletAllowanceView {
	/// Statement limits and lite membership, from People.
	pub people: Observation<PeopleAllowance>,
	/// PGAS balance and claim size, from Asset Hub, in atomic units.
	pub asset_hub: Observation<pgas::PgasBalance>,
}

/// An observation does not represent failed reads as missing allowances.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Observation<T> {
	/// A successful observation from the named block.
	Observed {
		/// Finalized block observed on this chain.
		block: String,
		/// Decoded allowance data.
		value: T,
	},
	/// No reliable observation was possible.
	Unavailable {
		/// Diagnostic; suitable for local tooling, not product UI.
		reason: String,
	},
}

/// Resource limits and the lite member's read-only ring status.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleAllowance {
	/// Absent only when this account has no statement allowance record.
	pub statement: Option<StatementAllowance>,
	/// Status of the active wallet's lite-person member at the same block.
	pub membership: LiteMembership,
}

/// The current inclusion state, not a proof of entitlement at a future block.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LiteMembership {
	/// No People membership record.
	Missing,
	/// People has a record but the member cannot yet prove inclusion.
	NotIncluded {
		/// Runtime state (onboarding or suspended).
		state: &'static str,
	},
	/// Ring metadata for an included member.
	Included {
		/// Ring index in the lite collection.
		index: u32,
		/// People ring root revision, not necessarily imported on Asset Hub.
		revision: u32,
		/// Ring size exponent.
		exponent: u8,
	},
}

impl WalletAccountHolder {
	/// Capture a wallet activation for bounded personhood operations.
	pub fn wallet_personhood(self: &Arc<Self>, session: AuthoritySession) -> WalletPersonhood {
		WalletPersonhood { wallet: Arc::downgrade(self), session }
	}
}

impl WalletPersonhood {
	fn wallet(&self) -> Result<Arc<WalletAccountHolder>, AuthorityError> {
		self.wallet.upgrade().ok_or(AuthorityError::Disconnected)
	}

	/// Authenticate to an attester by signing `SHA256(challenge || client_id || SHA256(body))`.
	/// `client_id` is also the required signer, so a stale host operation cannot sign as another
	/// identity.
	pub fn attester_proof(
		&self,
		client_id: [u8; 32],
		challenge: &[u8],
		body_digest: [u8; 32],
	) -> Result<[u8; 64], AuthorityError> {
		if challenge.is_empty() || challenge.len() > 1024 {
			return Err(failed("invalid attester challenge length"));
		}
		let mut digest = Sha256::new();
		digest.update(challenge);
		digest.update(client_id);
		digest.update(body_digest);
		let digest = digest.finalize();
		self.wallet()?.with_keys(&self.session, |keys| {
			let signer = attester_signer(keys, client_id)?;
			Ok(signer.sign_simple(SR25519_SIGNING_CONTEXT, &digest).to_bytes())
		})
	}

	/// Build the attester JSON body using clocks and signing contexts from the configured chains.
	/// Does not make an HTTP request or change local registration state.
	pub async fn registration_body(
		&self,
		candidate: [u8; 32],
		verifier: [u8; 32],
		username: &str,
		reserved: Option<&str>,
	) -> Result<String, AuthorityError> {
		if !is_registrable_full_label(username) ||
			username.len() + 3 > MAX_BASE_LABEL_LEN ||
			reserved.is_some_and(|name| !is_registrable_full_label(name))
		{
			return Err(failed("invalid lite username or reservation label"));
		}
		let wallet = self.wallet()?;
		wallet.require_current_session(&self.session).map_err(failed)?;
		let chains = wallet.services.stack().chains();
		let (people, asset_hub, vrf) = futures::try_join!(
			verified_rpc(&wallet, chains.people),
			verified_rpc(&wallet, chains.asset_hub),
			async { vrf::load().await.map_err(failed) },
		)?;
		let (people_at, asset_at) =
			futures::try_join!(people.finalized_head(), asset_hub.finalized_head())
				.map_err(failed)?;
		let (people_metadata, asset_metadata, time) = futures::try_join!(
			fetch_metadata_at(&people, &people_at),
			fetch_metadata_at(&asset_hub, &asset_at),
			read_chain_seconds_at(&asset_hub, &asset_at),
		)
		.map_err(failed)?;
		let contexts = SigningContexts {
			people: attester_context(
				people_metadata.constant("PeopleLite", attestation::SIGNING_CONTEXT_CONSTANT),
			)?,
			asset_hub: attester_context(
				asset_metadata.constant("DotnsGateway", attestation::SIGNING_CONTEXT_CONSTANT),
			)?,
		};
		wallet.with_keys(&self.session, |keys| {
			let signer = attester_signer(keys, candidate)?;
			let entropy =
				Zeroizing::new(keys.entropy.derive_lite_person_ring_vrf_entropy(keys.stack.tld()));
			let member = vrf.member(&entropy).map_err(failed)?;
			let request = RegistrationRequest {
				verifier_account_id: verifier,
				username_base: username,
				reserved_username: reserved,
				dotns_signed_at_secs: time,
				contexts,
			};
			let registration = attestation::build_lite_registration_with(
				&keys.entropy,
				signer,
				request,
				member,
				|message| {
					vrf.sign(&entropy, message)
						.map_err(|error| error.to_string())?
						.try_into()
						.map_err(|_| "invalid ring-VRF proof size".into())
				},
			)
			.map_err(failed)?;
			Ok(registration.request_body(username, reserved, time).to_string())
		})
	}

	/// Inspect allowances for an explicitly selected identity and PGAS target; no claims or writes.
	pub async fn allowances(
		&self,
		statement_account: [u8; 32],
		pgas_account: [u8; 32],
	) -> Result<WalletAllowanceView, AuthorityError> {
		let wallet = self.wallet()?;
		wallet.require_current_session(&self.session).map_err(failed)?;
		let vrf = vrf::load().await.map_err(failed)?;
		let member = wallet.with_keys::<_, AuthorityError>(&self.session, |keys| {
			attester_signer(keys, statement_account)?;
			let entropy =
				Zeroizing::new(keys.entropy.derive_lite_person_ring_vrf_entropy(keys.stack.tld()));
			vrf.member(&entropy).map_err(failed)
		})?;
		let chains = wallet.services.stack().chains();
		let (people, asset_hub) = futures::join!(
			observe(&wallet, chains.people, async |rpc, at| read_people(
				rpc,
				at,
				&statement_account,
				&member
			)
			.await),
			observe(&wallet, chains.asset_hub, async |rpc, at| {
				let metadata = fetch_metadata_at(rpc, at).await?;
				pgas::read_balance_at(rpc, &metadata, &pgas_account, at).await
			}),
		);
		wallet.require_current_session(&self.session).map_err(failed)?;
		Ok(WalletAllowanceView { people, asset_hub })
	}

	/// Read whether the Asset Hub subscriber can verify the specified lite-ring revision.
	/// Use this against the People ring index and revision reported in `allowances`.
	pub async fn lite_ring_revision(
		&self,
		index: u32,
		revision: u32,
	) -> Result<Observation<pgas::RevisionStatus>, AuthorityError> {
		let wallet = self.wallet()?;
		wallet.require_current_session(&self.session)?;
		let asset_hub = wallet.services.stack().chains().asset_hub;
		let result = observe(&wallet, asset_hub, async |rpc, at| {
			let metadata = fetch_metadata_at(rpc, at).await?;
			pgas::read_revision_status_at(
				rpc,
				&metadata,
				PersonhoodCollection::LitePeople,
				index,
				revision,
				at,
			)
			.await
		})
		.await;
		wallet.require_current_session(&self.session)?;
		Ok(result)
	}
}

fn attester_signer(
	keys: &WalletKeys,
	expected: [u8; 32],
) -> Result<schnorrkel::Keypair, AuthorityError> {
	let canonical = keys.identity_keypair().map_err(failed)?;
	if canonical.public.to_bytes() == expected {
		return Ok(canonical);
	}
	let uid = format!("uid.{}", keys.stack.tld()).parse().map_err(failed)?;
	let legacy = keys.entropy.derive_product_keypair(&uid, index_bytes(0)).map_err(failed)?;
	if legacy.public.to_bytes() == expected {
		Ok(legacy)
	} else {
		Err(failed("account is not a local identity on the selected stack"))
	}
}

fn attester_context(raw: Option<&[u8]>) -> Result<Option<[u8; 32]>, AuthorityError> {
	raw.map(|bytes| bytes.try_into().map_err(|_| failed("invalid pallet signing context width")))
		.transpose()
}

fn failed(reason: impl std::fmt::Display) -> AuthorityError {
	AuthorityError::Unavailable { reason: reason.to_string() }
}

async fn verified_rpc(
	wallet: &WalletAccountHolder,
	genesis: [u8; 32],
) -> Result<RpcClient, AuthorityError> {
	let rpc = wallet
		.services
		.chain
		.rpc_client("wallet personhood", &genesis)
		.await
		.map_err(failed)?;
	Ok(RpcClient::new(SubxtRpcClient::new(rpc)))
}

async fn observe<T>(
	wallet: &WalletAccountHolder,
	genesis: [u8; 32],
	read: impl AsyncFnOnce(&RpcClient, &str) -> Result<T, StatementAllowanceError>,
) -> Observation<T> {
	let result = async {
		let rpc = verified_rpc(wallet, genesis).await?;
		let block = rpc.finalized_head().await.map_err(failed)?;
		let value = read(&rpc, &block).await.map_err(failed)?;
		Ok::<_, AuthorityError>(Observation::Observed { block, value })
	}
	.await;
	result.unwrap_or_else(|error| Observation::Unavailable { reason: error.to_string() })
}

async fn read_people(
	rpc: &RpcClient,
	at: &str,
	account: &[u8; 32],
	member: &[u8; 32],
) -> Result<PeopleAllowance, StatementAllowanceError> {
	let (metadata, statement) = futures::try_join!(
		fetch_metadata_at(rpc, at),
		read_statement_allowance_at(rpc, account, at)
	)?;
	let collection = PersonhoodCollection::LitePeople;
	let membership =
		match ring::read_member_ring_index_at(rpc, &metadata, collection, member, at).await {
			Ok(index) => {
				let (revision, exponent) = futures::try_join!(
					ring::read_ring_revision(rpc, &metadata, collection, index, at),
					ring::read_ring_exponent(rpc, &metadata, collection, at),
				)?;
				LiteMembership::Included { index, revision, exponent }
			},
			Err(StatementAllowanceError::Ring(RingError::MemberRecordMissing)) => {
				LiteMembership::Missing
			},
			Err(StatementAllowanceError::Ring(RingError::MemberNotIncluded { status })) => {
				LiteMembership::NotIncluded { state: status }
			},
			Err(error) => return Err(error),
		};
	Ok(PeopleAllowance { statement, membership })
}
