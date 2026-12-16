//! Wallet account execution and access to other products' keys.

use super::{
	UndeliveredGrant, UndeliveredGrantKind, WalletAccountHolder, WalletKeys, allowance::IssuedGrant,
};
use std::sync::Arc;

use crate::{
	host_internal::{
		extrinsic::{Sr25519Signer, build_signed_transaction, local_transaction_metadata},
		sso_messages::{
			HonourError, HonourOperation, HonourStatusQuery, HonourStatusResponse,
			OnExistingAllowancePolicy, RingVrfError,
		},
		transaction::sign_extrinsic_payload,
	},
	host_logic::{
		media_protocol::UnsignedAdvertisement,
		product_account::{SR25519_SIGNING_CONTEXT, personhood_product_id},
		raw_signing::raw_payload_bytes,
		session::{SessionInfo, SessionState},
	},
	platform::{PermissionAuthorizationStatus, ProductId},
	runtime::{
		allowances::AllowanceResource,
		authority::{
			AccountGrant, AccountGrantOutcome, AccountHolder, AccountInvocation, AuthorityError,
			AuthoritySession, CreateTransactionAuthorityRequest, GrantKeeping, ReviewPrompt,
			SignPayloadAuthorityRequest, SignRawAuthorityRequest, SubtreeResolution,
		},
		contacts::ContactHandleKey,
		product_manifest::{
			AuthorizedAccess, require_context_access, ring_vrf_key_access_granted,
			ring_vrf_key_access_granted_or_consent,
		},
		remote_authority_call, remote_authority_context,
		ring_vrf_registry::apply_ring_vrf_disclosure,
		served::Served,
		signing_host::ring_vrf::{MemberCandidate, context_bytes, create_proof},
		statement_allowance::collection::PersonhoodCollection,
		until_cancelled,
		vrf::{self, Vrf},
	},
};
use futures::{
	StreamExt,
	stream::{self, BoxStream},
};
use truapi::{
	latest as api,
	latest::{
		DerivationIndex, HostAccountCreateProofRequest, HostAccountGetAliasRequest,
		HostAccountListRingVrfKeysRequest, HostAccountRegisterRingVrfKeyRequest,
		HostAccountRingVrfSignRequest, ProductAccountId, RingLocation, RingLocationJunction,
	},
};

impl WalletAccountHolder {
	/// Keep grants for the current wallet activation.
	pub const GRANT_KEEPING: GrantKeeping = GrantKeeping::Wallet;

	fn is_lite_person_handle(&self, handle: &ProductAccountId) -> bool {
		handle.derivation_index == DerivationIndex::Index(1) &&
			handle.dot_ns_identifier == personhood_product_id(self.network_suffix())
	}

	fn registered_entropy(
		&self,
		keys: &WalletKeys,
		session: &AuthoritySession,
		handle: &ProductAccountId,
		entry: &api::RegisteredRingVrfKey,
		vrf: &Vrf,
	) -> Result<zeroize::Zeroizing<[u8; 32]>, RingVrfError> {
		let entropy = keys.ring_vrf_entropy(handle)?;
		if entry.public_key == Some(vrf.member(&entropy)?) {
			return Ok(entropy);
		}
		if self.is_lite_person_handle(handle) && session.lite_username.is_some() {
			let legacy =
				zeroize::Zeroizing::new(keys.entropy.derive_lite_person_ring_vrf_entropy("dot"));
			if entry.public_key == Some(vrf.member(&legacy)?) {
				return Ok(legacy);
			}
		}
		Err(RingVrfError::Unknown {
			reason: "registered ring-VRF public key does not match the active wallet".to_string(),
		})
	}

	pub(crate) async fn ensure_legacy_lite_person_provider(
		&self,
		people_chain_id: [u8; 32],
		owner: &ProductId,
	) -> Result<(), RingVrfError> {
		let session = self
			.current_session()
			.ok_or(RingVrfError::Unknown { reason: "no active session".to_string() })?;
		if session.lite_username.is_none() {
			return Ok(());
		}
		let handle = ProductAccountId {
			dot_ns_identifier: owner.clone(),
			derivation_index: DerivationIndex::Index(1),
		};
		if !self.is_lite_person_handle(&handle) {
			return Err(RingVrfError::NotAllowlisted);
		}
		let vrf = vrf::load().await?;
		let public_key = self.with_keys(&session, |keys| {
			vrf.member(&keys.entropy.derive_lite_person_ring_vrf_entropy("dot"))
		})?;
		if let Some(existing) = self.registered_ring_vrf_entry(&session, &handle).await? &&
			existing.public_key != Some(public_key)
		{
			return Ok(());
		}
		let ring = RingLocation {
			chain_id: people_chain_id,
			junctions: vec![
				RingLocationJunction::PalletInstance(67),
				RingLocationJunction::CollectionId(
					PersonhoodCollection::LitePeople.identifier().to_vec(),
				),
			],
		};
		self.record_registration(&session, handle, ring, public_key).await
	}

	async fn migrated_lite_key_access(
		&self,
		invocation: &AccountInvocation<'_>,
		handle: &ProductAccountId,
		context: &api::ProductProofContext,
	) -> Result<Option<AuthorizedAccess>, RingVrfError> {
		let session = invocation.session;
		if !self.is_lite_person_handle(handle) || session.lite_username.is_none() {
			return Ok(None);
		}
		let Some(entry) = self.registered_ring_vrf_entry(session, handle).await? else {
			return Ok(None);
		};
		let vrf = vrf::load().await?;
		let migrated = self.with_keys(session, |keys| {
			let legacy =
				zeroize::Zeroizing::new(keys.entropy.derive_lite_person_ring_vrf_entropy("dot"));
			Ok::<_, RingVrfError>(entry.public_key == Some(vrf.member(&legacy)?))
		})?;
		if !migrated {
			return Ok(None);
		}
		let caller = invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?;
		let owner = &handle.dot_ns_identifier;
		if !context.product_id.same_product_on_one_network(caller) &&
			!context.product_id.same_product_on_one_network(owner)
		{
			return Err(RingVrfError::NotAllowlisted);
		}
		let decision = until_cancelled(
			invocation.call,
			self.consent.account_access_explicit(
				caller,
				owner,
				self.services.platform.as_ref(),
				|| self.require_current_session(session).is_ok(),
			),
		)
		.await;
		self.require_current_session(session)?;
		let decision = decision?.map_err(|error| match error {
			crate::runtime::product_consent::AccountAccessError::Superseded => {
				RingVrfError::Rejected
			},
			error => RingVrfError::Unknown { reason: error.to_string() },
		})?;
		if decision != PermissionAuthorizationStatus::Authorized {
			return Err(RingVrfError::Rejected);
		}
		Ok(Some(AuthorizedAccess { caller: caller.clone(), owner: owner.clone() }))
	}

	fn caller_key_handle(
		invocation: &AccountInvocation<'_>,
		index: DerivationIndex,
	) -> Result<ProductAccountId, RingVrfError> {
		let owner = invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?;
		Ok(ProductAccountId { dot_ns_identifier: owner.clone(), derivation_index: index })
	}

	async fn derive_ring_vrf_member(
		&self,
		session: &AuthoritySession,
		handle: &ProductAccountId,
	) -> Result<[u8; 32], RingVrfError> {
		let vrf = vrf::load().await?;
		self.with_keys(session, |keys| vrf.member(&*keys.ring_vrf_entropy(handle)?))
	}

	async fn record_registration(
		&self,
		session: &AuthoritySession,
		handle: ProductAccountId,
		ring: RingLocation,
		public_key: [u8; 32],
	) -> Result<(), RingVrfError> {
		let mut update = self.ring_vrf_registry.prepare_update(session.public_key).await?;
		self.require_current_session(session)?;
		update.register(handle, ring, public_key)?;
		update.persist().await?;
		self.require_current_session(session)?;
		Ok(())
	}

	/// Derive the product's hard-subtree public key from the active session root.
	/// Returns `None` when no session is active.
	pub fn derive_subtree_public_key(
		&self,
		product_id: &ProductId,
	) -> Result<Option<[u8; 32]>, AuthorityError> {
		let Some(session) = self.current_session() else {
			return Ok(None);
		};
		self.with_keys(&session, |keys| {
			Ok(keys.product_subtree_keypair(product_id)?.public.to_bytes())
		})
		.map(Some)
	}

	fn transaction_keypair(
		keys: &WalletKeys,
		request: &CreateTransactionAuthorityRequest,
	) -> Result<schnorrkel::Keypair, AuthorityError> {
		match request {
			// The product account is authoritative and caller-scoping is
			// enforced upstream, so the derived key defines the signer.
			CreateTransactionAuthorityRequest::Product(payload) => {
				keys.product_keypair(&payload.signer)
			},
			CreateTransactionAuthorityRequest::LegacyAccount { product_account, request } => {
				let keypair = keys.product_keypair(product_account)?;
				// Defense-in-depth: the slot-zero key must match the legacy
				// signer the caller asked for (also validated upstream). Never
				// sign with a diverging key.
				if keypair.public.to_bytes() != request.signer {
					return Err(AuthorityError::Unknown {
						reason: "signing host: legacy signer does not match the product \
                                 slot-zero account"
							.to_string(),
					});
				}
				Ok(keypair)
			},
			CreateTransactionAuthorityRequest::IdentityAccount(request) => {
				keys.identity_keypair_for(request.signer)
			},
		}
	}

	async fn register_builtin_personhood_keys_if_needed(
		&self,
		session: &AuthoritySession,
		owner: &ProductId,
	) -> Result<(), RingVrfError> {
		if owner != &personhood_product_id(self.services.stack().tld()) {
			return Ok(());
		}
		let chain_id = self.services.stack().chains().people;
		let entries = self.ring_vrf_registry.owner_entries(session.public_key, owner).await?;
		let missing = [(PersonhoodCollection::People, 0), (PersonhoodCollection::LitePeople, 1)]
			.into_iter()
			.filter(|(collection, index)| {
				!entries.iter().any(|entry| {
					entry.handle.derivation_index == DerivationIndex::Index(*index) &&
						entry.rings.iter().any(|ring| {
							ring.chain_id == chain_id &&
								matches!(
									ring.junctions.as_slice(),
									[RingLocationJunction::PalletInstance(_), RingLocationJunction::CollectionId(identifier)]
										if identifier.as_slice() == collection.identifier()
								)
						})
				})
			})
			.collect::<Vec<_>>();
		if missing.is_empty() {
			self.require_current_session(session)?;
			return Ok(());
		}
		let pallet_index = self.ring_resolver.members_pallet_index(&chain_id).await?;
		let vrf = vrf::load().await?;
		for (collection, index) in missing {
			let handle = ProductAccountId {
				dot_ns_identifier: owner.clone(),
				derivation_index: DerivationIndex::Index(index),
			};
			let public_key =
				self.with_keys(session, |keys| vrf.member(&*keys.ring_vrf_entropy(&handle)?))?;
			let ring = RingLocation {
				chain_id,
				junctions: vec![
					RingLocationJunction::PalletInstance(pallet_index),
					RingLocationJunction::CollectionId(collection.identifier().to_vec()),
				],
			};
			self.record_registration(session, handle, ring, public_key).await?;
		}
		Ok(())
	}

	async fn registered_ring_vrf_entry(
		&self,
		session: &AuthoritySession,
		handle: &ProductAccountId,
	) -> Result<Option<api::RegisteredRingVrfKey>, RingVrfError> {
		self.require_current_session(session)?;
		let entry = self.ring_vrf_registry.entry(session.public_key, handle).await?;
		self.require_current_session(session)?;
		Ok(entry)
	}

	async fn registered_ring_vrf_entry_for_ring(
		&self,
		session: &AuthoritySession,
		handle: &ProductAccountId,
		ring: &RingLocation,
	) -> Result<api::RegisteredRingVrfKey, RingVrfError> {
		let entry = self
			.registered_ring_vrf_entry(session, handle)
			.await?
			.ok_or(RingVrfError::KeyNotRegistered)?;
		if !entry.rings.contains(ring) {
			return Err(RingVrfError::KeyNotInRing);
		}
		Ok(entry)
	}

	/// Whether the invocation's caller may act on `handle`'s ring-VRF key.
	///
	/// Delegates to [`ring_vrf_key_access_granted`], which resolves the owner's
	/// manifest here rather than trusting the request: on this role the
	/// request can have arrived over the pairing wire.
	async fn require_ring_vrf_key_access(
		&self,
		invocation: &AccountInvocation<'_>,
		handle: &ProductAccountId,
	) -> Result<(ProductAccountId, AuthorizedAccess), RingVrfError> {
		let access = ring_vrf_key_access_granted(
			&self.services,
			self.services.platform.as_ref(),
			invocation.caller.product_id().ok_or(RingVrfError::Rejected)?.clone(),
			handle,
		)
		.await?;
		Ok((
			ProductAccountId {
				dot_ns_identifier: access.owner.clone(),
				derivation_index: handle.derivation_index.clone(),
			},
			access,
		))
	}

	async fn require_account_access(
		&self,
		invocation: &AccountInvocation<'_>,
		requester: &ProductId,
		owner: &ProductId,
	) -> Result<(), RingVrfError> {
		let access =
			self.consent
				.account_access(requester, owner, self.services.platform.as_ref(), || {
					self.require_current_session(invocation.session).is_ok()
				});
		let status = until_cancelled(invocation.call, access).await;
		self.require_current_session(invocation.session)?;
		let status = status?.map_err(|error| match error {
			crate::runtime::product_consent::AccountAccessError::Superseded => {
				RingVrfError::Rejected
			},
			error => RingVrfError::Unknown { reason: error.to_string() },
		})?;
		if status == PermissionAuthorizationStatus::Authorized {
			Ok(())
		} else {
			Err(RingVrfError::Rejected)
		}
	}
}

#[async_trait::async_trait]
impl AccountHolder for WalletAccountHolder {
	fn current_session(&self) -> Option<AuthoritySession> {
		let state = self.lifecycle.lock().expect("wallet lifecycle mutex poisoned");
		let session = self.session_state.current()?;
		state.keys.as_ref()?;
		Some(state.session(&session))
	}

	fn session_state(&self) -> Arc<SessionState> {
		WalletAccountHolder::session_state(self)
	}

	fn require_current_session(
		&self,
		session: &AuthoritySession,
	) -> Result<SessionInfo, AuthorityError> {
		self.lifecycle
			.lock()
			.expect("wallet lifecycle mutex poisoned")
			.require_session(self.session_state.current(), session)
	}

	/// The install-wide secret this host answers pairing proposals with,
	/// generated and persisted on first read.
	async fn device_encryption_secret(&self) -> Result<Option<[u8; 32]>, AuthorityError> {
		self.encryption_secret()
			.await
			.map(Some)
			.map_err(|reason| AuthorityError::Unknown { reason })
	}

	/// Issue the grants one at a time, each on a task that outlives the call.
	///
	/// The stream's final step, reached once every resource has been
	/// answered and the consumer polls past the last outcome, settles what
	/// the product was owed for the kinds this request registered itself and
	/// the kinds it asked for under `Increase` and was served from the owed
	/// registration instead, as [`IssuedGrant::settles`] records. It does so
	/// only if the call is not withdrawn at that moment. An `Ignore` request
	/// served from an existing registration, as the host's internal key
	/// paths usually are, settles nothing, so what was registered stays owed
	/// until the product's own request is served from it. A request that was
	/// withdrawn or failed partway never reaches that step. Every consumer
	/// drains the stream to its end: [`HostAccounts`] collects every outcome
	/// into the response, the SSO service does the same for the pairing
	/// host, and [`Self::ensure_allowance`] polls past its one outcome.
	///
	/// Accepted edges: a withdrawal landing between that check and the
	/// dispatcher's own withdrawn check reaches the product as `Cancelled`
	/// with the debt settled, which costs one slot in a window well under a
	/// millisecond; concurrent requests from one product may be served from
	/// the same registration; and a grant the host then fails to retain is
	/// answered `NotAvailable` while its kind is still settled.
	///
	/// [`HostAccounts`]: crate::runtime::host_accounts::HostAccounts
	async fn allocate_grants<'a>(
		&'a self,
		invocation: AccountInvocation<'a>,
		request: api::HostRequestResourceAllocationRequest,
		policy: OnExistingAllowancePolicy,
	) -> Result<BoxStream<'a, Result<AccountGrantOutcome, AuthorityError>>, AuthorityError> {
		let product_id = invocation.caller.product_id().ok_or(AuthorityError::Rejected)?.clone();
		let revision = self.product_revision(invocation.session, &product_id)?;
		Ok(stream::unfold(
			(request.resources.into_iter(), product_id, invocation, Vec::new()),
			move |(mut resources, product_id, invocation, mut granted)| async move {
				let allocation = super::ProductAllocation {
					session: invocation.session,
					product_id: &product_id,
					revision,
					call: invocation.call,
				};
				let Some(resource) = resources.next() else {
					if allocation.require_current(self).is_ok() {
						for kind in granted {
							let grant =
								UndeliveredGrant::new(invocation.session, product_id.clone(), kind);
							self.clear_undelivered_grant(&grant).await;
						}
					}
					return None;
				};
				let kind = UndeliveredGrantKind::of(&resource);
				let outcome = async {
					allocation.require_current(self)?;
					// Checked before the work, not after: withholding is the suite
					// saying this resource is refused, so performing the allocation
					// and then reporting a refusal would leave the two disagreeing.
					#[cfg(feature = "test-host")]
					self.resource_controls.refuse_withheld(&resource)?;
					self.allocate_resource_detached(allocation, resource, policy).await
				}
				.await;
				let outcome =
					allocation.require_revision(self).and(outcome.map_err(AuthorityError::from));
				let outcome = match outcome {
					Ok(IssuedGrant { grant, settles }) => {
						if settles {
							granted.extend(kind);
						}
						Ok(AccountGrantOutcome::Allocated(grant))
					},
					Err(error @ (AuthorityError::Disconnected | AuthorityError::Cancelled(_))) => {
						Err(error)
					},
					Err(AuthorityError::Rejected) => Ok(AccountGrantOutcome::Rejected),
					Err(error) => {
						Ok(AccountGrantOutcome::NotAvailable { reason: Some(error.to_string()) })
					},
				};
				Some((outcome, (resources, product_id, invocation, granted)))
			},
		)
		.boxed())
	}

	async fn ensure_allowance(
		&self,
		invocation: AccountInvocation<'_>,
		resource: AllowanceResource,
		policy: OnExistingAllowancePolicy,
	) -> Result<AccountGrant, AuthorityError> {
		let resource = match resource {
			AllowanceResource::StatementStore => api::AllocatableResource::StatementStoreAllowance,
			AllowanceResource::Bulletin => api::AllocatableResource::BulletinAllowance,
		};
		let mut grants = self
			.allocate_grants(
				invocation,
				api::HostRequestResourceAllocationRequest { resources: vec![resource] },
				policy,
			)
			.await?;
		let outcome = grants.next().await.transpose()?;
		// Polling past the outcome is what settles the debt it was served from.
		while grants.next().await.is_some() {}
		match outcome {
			Some(AccountGrantOutcome::Allocated(grant)) => Ok(grant),
			Some(AccountGrantOutcome::NotAvailable { reason }) => {
				Err(AuthorityError::Unavailable {
					reason: reason.unwrap_or_else(|| "Allowance unavailable".to_string()),
				})
			},
			Some(AccountGrantOutcome::Rejected) | None => Err(AuthorityError::Rejected),
		}
	}

	async fn product_subtree_public_key<'a>(
		&'a self,
		invocation: AccountInvocation<'a>,
		product_id: &'a ProductId,
	) -> Result<SubtreeResolution<'a>, AuthorityError> {
		self.with_keys(invocation.session, |keys| {
			Ok(SubtreeResolution::Known(
				keys.product_subtree_keypair(product_id)?.public.to_bytes(),
			))
		})
	}

	async fn sign_vrf(
		&self,
		invocation: AccountInvocation<'_>,
		request: api::HostAccountSignVrfRequest,
	) -> Result<api::VrfSignature, AuthorityError> {
		self.with_keys(invocation.session, |keys| {
			let keypair = keys.product_keypair(&request.account)?;
			let (pre_output, proof) = crate::dynamic_vrf::sign_dynamic_vrf(
				&keypair,
				&request.transcript_label,
				request.items.iter().map(|item| (item.label.as_slice(), item.value.as_slice())),
			);
			Ok(api::VrfSignature { pre_output, proof })
		})
	}

	async fn sign_payload(
		&self,
		invocation: AccountInvocation<'_>,
		request: SignPayloadAuthorityRequest,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		self.require_current_session(invocation.session)?;
		let cx = remote_authority_context(invocation.call);
		remote_authority_call(&cx, async {
			self.with_keys(invocation.session, |keys| {
				let (account, payload) = match request {
					SignPayloadAuthorityRequest::Product(request) => {
						let request = request.into_inner();
						(request.account, request.payload)
					},
					SignPayloadAuthorityRequest::LegacyAccount { product_account, request } => {
						(product_account.into_inner(), request.payload)
					},
				};
				Ok(sign_extrinsic_payload(&keys.product_keypair(&account)?, payload)?)
			})
		})
		.await
	}

	async fn sign_raw(
		&self,
		invocation: AccountInvocation<'_>,
		request: SignRawAuthorityRequest,
		watermarked: bool,
	) -> Result<api::HostSignPayloadResponse, AuthorityError> {
		self.require_current_session(invocation.session)?;
		let cx = remote_authority_context(invocation.call);
		remote_authority_call(&cx, async {
			self.with_keys(invocation.session, |keys| {
				let (keypair, payload) = match request {
					SignRawAuthorityRequest::Product(request) => {
						let request = request.into_inner();
						(keys.product_keypair(&request.account)?, request.payload)
					},
					SignRawAuthorityRequest::LegacyAccount { product_account, request } => {
						(keys.product_keypair(&product_account)?, request.payload)
					},
					SignRawAuthorityRequest::IdentityAccount { account, request } => {
						(keys.identity_keypair_for(account)?, request.payload)
					},
				};
				let message = raw_payload_bytes(payload, watermarked)?;
				let signature = keypair
					.secret
					.sign_simple(SR25519_SIGNING_CONTEXT, &message, &keypair.public)
					.to_bytes();
				Ok(api::HostSignPayloadResponse {
					signature: signature.to_vec(),
					signed_transaction: None,
				})
			})
		})
		.await
	}

	async fn create_transaction(
		&self,
		invocation: AccountInvocation<'_>,
		request: CreateTransactionAuthorityRequest,
	) -> Result<api::HostCreateTransactionResponse, AuthorityError> {
		self.require_current_session(invocation.session)?;
		let cx = remote_authority_context(invocation.call);
		remote_authority_call(&cx, async {
			self.with_keys(invocation.session, |keys| {
				Self::transaction_keypair(keys, &request).map(|_| ())
			})?;
			let (genesis_hash, call_data, extensions, tx_ext_version) = match &request {
				CreateTransactionAuthorityRequest::Product(payload) => (
					payload.genesis_hash,
					&payload.call_data,
					&payload.extensions,
					payload.tx_ext_version,
				),
				CreateTransactionAuthorityRequest::LegacyAccount { request, .. } |
				CreateTransactionAuthorityRequest::IdentityAccount(request) => (
					request.genesis_hash,
					&request.call_data,
					&request.extensions,
					request.tx_ext_version,
				),
			};
			let metadata = local_transaction_metadata(&self.services.chain, genesis_hash).await?;
			self.with_keys(invocation.session, |keys| {
				let keypair = Self::transaction_keypair(keys, &request)?;
				Ok(api::HostCreateTransactionResponse {
					transaction: build_signed_transaction(
						&Sr25519Signer::from_keypair(&keypair),
						genesis_hash,
						call_data,
						extensions,
						tx_ext_version,
						metadata,
					)?,
				})
			})
		})
		.await
	}

	async fn account_alias(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<HostAccountGetAliasRequest>,
	) -> Result<api::ContextualAlias, RingVrfError> {
		let session = invocation.session;
		self.require_current_session(session)?;
		let requester = invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?;
		// Aliases expose the same identity as `create_proof`, so both must enforce
		// the same RFC-0024 grant and context restrictions.
		let key_access = match self
			.migrated_lite_key_access(&invocation, &request.key_handle, &request.context)
			.await?
		{
			Some(access) => Ok(access),
			None => {
				ring_vrf_key_access_granted_or_consent(
					&self.services,
					self.services.platform.as_ref(),
					requester.clone(),
					&request.key_handle,
				)
				.await
			},
		};
		let granted = match key_access {
			Ok(access) => Some(access),
			Err(RingVrfError::NotAllowlisted) => None,
			Err(err) => return Err(err),
		};
		// The context is held to the same rule as on `create_proof`: the alias and
		// the proof come from one VRF evaluation.
		let key_handle = match granted {
			Some(access) => {
				require_context_access(&self.services, &access, &request.context).await?;
				ProductAccountId {
					dot_ns_identifier: access.owner,
					derivation_index: request.key_handle.derivation_index.clone(),
				}
			},
			None => {
				// Permission lookups and prompts must use the same canonical identifiers.
				let owner = request.key_handle.dot_ns_identifier.clone();
				self.require_account_access(&invocation, requester, &owner).await?;
				ProductAccountId {
					dot_ns_identifier: owner,
					derivation_index: request.key_handle.derivation_index.clone(),
				}
			},
		};
		let vrf = vrf::load().await?;
		let entry = self
			.registered_ring_vrf_entry_for_ring(session, &key_handle, &request.ring_location)
			.await?;
		self.ring_resolver.validate(&request.ring_location).await?;
		let context = context_bytes(&request.context);
		self.with_keys(session, |keys| {
			let entropy = self.registered_entropy(keys, session, &key_handle, &entry, &vrf)?;
			let alias = vrf.alias(&entropy, &context)?;
			Ok(api::ContextualAlias { context, alias: alias.to_vec() })
		})
	}

	async fn create_proof(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<HostAccountCreateProofRequest>,
	) -> Result<api::HostAccountCreateProofResponse, RingVrfError> {
		let session = invocation.session;
		self.require_current_session(session)?;
		let (key_handle, access) = match self
			.migrated_lite_key_access(&invocation, &request.key_handle, &request.context)
			.await?
		{
			Some(access) => (request.key_handle.clone(), access),
			None => self.require_ring_vrf_key_access(&invocation, &request.key_handle).await?,
		};
		// A grant cannot expose the owner's alias in a third product's context unless
		// that product's manifest grants the caller `context`.
		require_context_access(&self.services, &access, &request.context).await?;
		let vrf = vrf::load().await?;
		let entry = self
			.registered_ring_vrf_entry_for_ring(session, &key_handle, &request.ring_location)
			.await?;
		let candidate = self.with_keys(session, |keys| {
			let entropy = self.registered_entropy(keys, session, &key_handle, &entry, &vrf)?;
			Ok::<_, RingVrfError>(MemberCandidate { member: vrf.member(&entropy)? })
		})?;
		let resolved = self.ring_resolver.resolve(&request.ring_location, &[candidate]).await?;
		// Proved outside the wallet lock, which would otherwise stall every
		// signing call, lock and wallet switch for the whole proof.
		let entropy = self.with_keys(session, |keys| {
			self.registered_entropy(keys, session, &key_handle, &entry, &vrf)
		})?;
		let context = context_bytes(&request.context);
		let (proof, alias) = create_proof(&vrf, &entropy, &resolved, &context, &request.message)?;
		self.require_current_session(session)?;
		Ok(api::HostAccountCreateProofResponse {
			proof,
			contextual_alias: api::ContextualAlias { context, alias: alias.to_vec() },
			ring_index: resolved.ring_index,
			ring_revision: resolved.ring_revision,
		})
	}

	async fn register_ring_vrf_key(
		&self,
		invocation: AccountInvocation<'_>,
		request: HostAccountRegisterRingVrfKeyRequest,
	) -> Result<[u8; 32], RingVrfError> {
		self.require_current_session(invocation.session)?;
		self.ring_resolver.validate(&request.ring).await?;
		let handle = Self::caller_key_handle(&invocation, request.index)?;
		let public_key = self.derive_ring_vrf_member(invocation.session, &handle).await?;
		self.record_registration(invocation.session, handle, request.ring, public_key)
			.await?;
		Ok(public_key)
	}

	async fn record_ring_vrf_key(
		&self,
		invocation: AccountInvocation<'_>,
		request: HostAccountRegisterRingVrfKeyRequest,
		public_key: [u8; 32],
	) -> Result<(), RingVrfError> {
		self.require_current_session(invocation.session)?;
		let handle = Self::caller_key_handle(&invocation, request.index)?;
		if self.derive_ring_vrf_member(invocation.session, &handle).await? != public_key {
			return Err(RingVrfError::Unknown {
				reason: "the kept AutoSigning key derives a different ring-VRF key".to_string(),
			});
		}
		self.record_registration(invocation.session, handle, request.ring, public_key)
			.await
	}

	async fn list_ring_vrf_keys(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<HostAccountListRingVrfKeysRequest>,
	) -> Result<Vec<api::RegisteredRingVrfKey>, RingVrfError> {
		let session = invocation.session;
		self.require_current_session(session)?;
		let owner = &request.owner;
		let caller = invocation.caller.product_id().ok_or(RingVrfError::NotAllowlisted)?;
		if caller != owner {
			self.require_account_access(&invocation, caller, owner).await?;
		}

		self.register_builtin_personhood_keys_if_needed(session, owner).await?;
		let mut entries = self.ring_vrf_registry.owner_entries(session.public_key, owner).await?;
		self.require_current_session(session)?;
		apply_ring_vrf_disclosure(&mut entries, request.disclosure);
		Ok(entries)
	}

	async fn ring_vrf_sign(
		&self,
		invocation: AccountInvocation<'_>,
		request: Served<HostAccountRingVrfSignRequest>,
	) -> Result<Vec<u8>, RingVrfError> {
		let session = invocation.session;
		self.require_current_session(session)?;
		let (key_handle, _access) =
			self.require_ring_vrf_key_access(&invocation, &request.key_handle).await?;
		let vrf = vrf::load().await?;
		let entry = self
			.registered_ring_vrf_entry(session, &key_handle)
			.await?
			.ok_or(RingVrfError::KeyNotRegistered)?;
		self.with_keys(session, |keys| {
			let entropy = self.registered_entropy(keys, session, &key_handle, &entry, &vrf)?;
			vrf.sign(&entropy, &request.message)
		})
	}

	async fn honour(
		&self,
		invocation: AccountInvocation<'_>,
		operation: HonourOperation,
		prompt: &ReviewPrompt<'_>,
	) -> Result<(), HonourError> {
		#[cfg(not(target_arch = "wasm32"))]
		return self.submit_honour(invocation, operation, prompt).await;
		#[cfg(target_arch = "wasm32")]
		{
			let _ = (invocation, operation, prompt);
			Err(HonourError::Unsupported)
		}
	}

	async fn certify_media_endpoint(
		&self,
		invocation: AccountInvocation<'_>,
		advertisement: UnsignedAdvertisement,
	) -> Result<[u8; 64], AuthorityError> {
		self.sign_media_advertisement(invocation.session, &advertisement)
	}

	fn sign_media_statement(
		&self,
		session: &AuthoritySession,
		payload: Vec<u8>,
		topics: Vec<[u8; 32]>,
		expires_at: u64,
	) -> Result<Vec<u8>, AuthorityError> {
		self.sign_media_packet(session, payload, topics, expires_at)
	}

	async fn honour_status(
		&self,
		invocation: AccountInvocation<'_>,
		query: HonourStatusQuery,
	) -> HonourStatusResponse {
		#[cfg(not(target_arch = "wasm32"))]
		return self.read_honour_status(invocation, query.subject).await;
		#[cfg(target_arch = "wasm32")]
		{
			let _ = (invocation, query);
			Err(HonourError::Unsupported)
		}
	}

	async fn sign_statement_store_product_payload(
		&self,
		invocation: AccountInvocation<'_>,
		account: ProductAccountId,
		payload: Vec<u8>,
	) -> Result<[u8; 64], AuthorityError> {
		let cx = remote_authority_context(invocation.call);
		remote_authority_call(&cx, async {
			self.with_keys(invocation.session, |keys| {
				let keypair = keys.product_keypair(&account)?;
				Ok(keypair
					.secret
					.sign_simple(SR25519_SIGNING_CONTEXT, &payload, &keypair.public)
					.to_bytes())
			})
		})
		.await
	}

	fn derive_entropy(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		context: &[u8],
	) -> Result<[u8; 32], AuthorityError> {
		self.with_keys(session, |keys| keys.derive_entropy(product_id, context))
	}

	fn contact_handle_key(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<ContactHandleKey, AuthorityError> {
		self.with_keys(session, |keys| Ok(keys.contact_handle_key(product_id)))
	}
}
