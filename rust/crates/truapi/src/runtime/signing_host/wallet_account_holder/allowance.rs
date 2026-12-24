//! Wallet resource approval and allowance issuance.

use crate::runtime::personhood::{
	PersonhoodCollection, PersonhoodMembership, PersonhoodProofError,
};
use core::sync::atomic::{AtomicBool, Ordering};

use futures::{channel::oneshot, lock::OwnedMutexGuard};
use tracing::{debug, warn};
use truapi::latest as api;

use super::{ProductAllocation, UndeliveredGrant, UndeliveredGrantKind, WalletAccountHolder};
use crate::{
	chain_runtime::RuntimeFailure,
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::product_account::ProductAccountError,
	platform::ProductId,
	runtime::{
		allowances::current_unix_secs,
		authority::{
			AccountGrant, Allowance, AuthorityError, AuthoritySession, AutoSigningKey,
			BulletinAllowanceKey, StatementStoreAllowanceKey,
		},
		statement_allowance::StatementAllowanceError,
		statement_store_rpc::StatementStoreRpcClientError,
	},
};

/// Leave the product runtime one minute to receive and process the SSO response
/// before its 300-second remote-authority deadline expires.
const BULLETIN_AUTHORIZATION_WAIT: std::time::Duration = std::time::Duration::from_mins(4);

/// Failure while deriving or allocating a Statement Store/Bulletin allowance.
#[derive(Debug, thiserror::Error, derive_more::From)]
pub enum AllowanceAllocationError {
	/// Signing host session or authority state was unavailable.
	#[error("{0}")]
	#[from(AuthorityError)]
	Authority(#[source] AuthorityError),
	/// Product-account key derivation failed.
	#[error("{0}")]
	#[from(ProductAccountError)]
	ProductAccount(#[source] ProductAccountError),
	/// Chain state, metadata, ring, slot, proof, or extrinsic allocation failed.
	#[error("{0}")]
	#[from(StatementAllowanceError, PersonhoodProofError)]
	StatementAllowance(#[source] StatementAllowanceError),
	/// Runtime service could not open the required Statement Store RPC client.
	#[error("{0}")]
	#[from(StatementStoreRpcClientError)]
	StatementStoreRpcClient(#[source] StatementStoreRpcClientError),
	/// Runtime service could not open the required Bulletin RPC client.
	#[error("{context}: {source}")]
	ChainRpcClient {
		/// Client context, naming which chain failed.
		context: &'static str,
		/// Chain runtime failure.
		#[source]
		source: RuntimeFailure,
	},
	/// The signing account is not in any personhood ring.
	#[error("signing account is not a personhood ring member; cannot grant {resource} allowance")]
	MissingPersonhoodMembership {
		/// Resource name.
		resource: &'static str,
	},
}

impl From<AllowanceAllocationError> for AuthorityError {
	fn from(error: AllowanceAllocationError) -> Self {
		match error {
			AllowanceAllocationError::Authority(err) |
			AllowanceAllocationError::StatementAllowance(StatementAllowanceError::Authority(
				err,
			)) => err,
			other => Self::Unavailable { reason: other.to_string() },
		}
	}
}

/// What an allocation step holds for the request that started it: whether
/// its submission has reached the chain, and the lock on the grant it
/// allocates until then.
///
/// The lock exists so a request for the same grant arriving while another's
/// registration is in flight reads what that registration leaves owed. The
/// owed record is written at the commit point, so the lock is released there
/// and the work after it, verification, the renewal ledger, the Bulletin
/// authorization wait and key reads, runs unlocked. A step that never
/// commits releases it when it ends.
pub(in crate::runtime::signing_host) struct Commitment {
	committed: AtomicBool,
	allocating: std::sync::Mutex<Option<OwnedMutexGuard<()>>>,
}

impl Commitment {
	fn holding(allocating: OwnedMutexGuard<()>) -> Self {
		Self {
			committed: AtomicBool::new(false),
			allocating: std::sync::Mutex::new(Some(allocating)),
		}
	}

	/// Whether the step submitted something the chain keeps.
	pub fn is_committed(&self) -> bool {
		self.committed.load(Ordering::Acquire)
	}

	/// Note the commit and release the allocation lock.
	fn commit(&self) {
		self.committed.store(true, Ordering::Release);
		drop(self.allocating.lock().expect("allocation guard mutex poisoned").take());
	}
}

/// A grant issued for a request, and whether that request settles what the
/// product was owed for it when it ends unwithdrawn: it does for a kind it
/// registered itself, and for a kind it asked for under `Increase` and was
/// served from the owed registration instead. An `Ignore` request served
/// from an existing registration, as the host's internal key paths usually
/// are, settles nothing.
pub(super) struct IssuedGrant {
	/// The grant.
	pub grant: AccountGrant,
	/// Whether the request's end settles the product's debt for it.
	pub settles: bool,
}

/// A product's statement-store allowance key, and the period it holds a slot in.
pub struct StatementStoreAllocation {
	/// sr25519 secret of the product's allowance account.
	pub secret: Vec<u8>,
	/// Allowance period the slot was found or claimed in.
	pub period: u32,
}

impl WalletAccountHolder {
	/// Allocate `resource` for `product_id` and answer with the grant.
	///
	/// A resource that spends one of the person's slots is allocated on a
	/// task of its own, which finishes whatever it submitted whether or not
	/// the call is still waiting. The task holds the lock on the
	/// grant from reading what the product is owed until its registration is
	/// recorded at the commit point, so a request for the same product and
	/// resource arriving while another's registration is in flight waits for
	/// that outcome and decides its policy on it: a product owed the resource
	/// is served from what was registered instead of registering more, and a
	/// request withdrawn while it waits answers at once. Allocations of other
	/// grants run alongside. The step records what it registers as owed; only
	/// the end of a request that was not withdrawn settles that debt, in
	/// [`AccountHolder::allocate_grants`](crate::runtime::authority::AccountHolder::allocate_grants).
	pub(super) async fn allocate_resource_detached(
		&self,
		allocation: ProductAllocation<'_>,
		resource: api::AllocatableResource,
		policy: OnExistingAllowancePolicy,
	) -> Result<IssuedGrant, AllowanceAllocationError> {
		let Some(kind) = UndeliveredGrantKind::of(&resource) else {
			let grant = self.allocate_resource(allocation, resource, policy, None).await?;
			return Ok(IssuedGrant { grant, settles: false });
		};
		let owed = UndeliveredGrant::new(allocation.session, allocation.product_id.clone(), kind);
		let wallet = self.shared().ok_or(AuthorityError::Disconnected)?;
		let session = allocation.session.clone();
		let call = allocation.call.clone();
		let revision = allocation.revision;
		let (deliver, delivered) = oneshot::channel();
		self.services.spawner.spawn(async move {
			let allocation = ProductAllocation {
				session: &session,
				product_id: &owed.product_id,
				revision,
				call: &call,
			};
			let commitment =
				Commitment::holding(wallet.undelivered.allocation_lock(&owed).lock_owned().await);
			let outcome: Result<IssuedGrant, AllowanceAllocationError> = async {
				allocation.require_current(&wallet)?;
				let downgraded = matches!(policy, OnExistingAllowancePolicy::Increase) &&
					wallet.is_grant_undelivered(&owed).await;
				let policy = if downgraded { OnExistingAllowancePolicy::Ignore } else { policy };
				let grant = wallet
					.allocate_resource(allocation, resource, policy, Some(&commitment))
					.await?;
				Ok(IssuedGrant { grant, settles: commitment.is_committed() || downgraded })
			}
			.await;
			drop(commitment);
			let _ = deliver.send(outcome);
		});
		delivered.await.map_err(|_| AuthorityError::Unavailable {
			reason: "the allocation ended without an outcome".to_string(),
		})?
	}

	async fn allocate_resource(
		&self,
		allocation: ProductAllocation<'_>,
		resource: api::AllocatableResource,
		policy: OnExistingAllowancePolicy,
		commitment: Option<&Commitment>,
	) -> Result<AccountGrant, AllowanceAllocationError> {
		allocation.require_current(self)?;
		let ProductAllocation { session, product_id, .. } = allocation;
		Ok(match resource {
			api::AllocatableResource::StatementStoreAllowance => {
				let allocation =
					self.allocate_statement_store_allowance(allocation, policy, commitment).await?;
				AccountGrant::Allowance(Allowance::StatementStore {
					key: StatementStoreAllowanceKey::from_secret_bytes(allocation.secret)?,
					period: Some(allocation.period),
				})
			},
			api::AllocatableResource::BulletinAllowance => {
				let secret =
					self.allocate_bulletin_allowance(allocation, policy, commitment).await?;
				AccountGrant::Allowance(Allowance::Bulletin(
					BulletinAllowanceKey::from_secret_bytes(secret)?,
				))
			},
			api::AllocatableResource::SmartContractAllowance(index) => {
				self.allocate_smart_contract_allowance(
					allocation, index, policy, commitment, false,
				)
				.await?;
				AccountGrant::SmartContract
			},
			api::AllocatableResource::ProductStatementStoreAllowance(index) => {
				self.allocate_product_statement_store_allowance(
					allocation, index, policy, commitment,
				)
				.await?;
				AccountGrant::ProductStatementStore
			},
			api::AllocatableResource::AutoSigning => {
				self.with_keys::<_, AuthorityError>(session, |keys| {
					Ok(AccountGrant::AutoSigning(AutoSigningKey::from_parts(
						keys.product_subtree_keypair(product_id)?.secret.to_bytes(),
						keys.ring_vrf_domain_entropy(product_id)?,
					)))
				})?
			},
		})
	}

	/// Issue a statement allowance with the period actually found or registered.
	///
	/// `call` is the request the allowance answers: once it is withdrawn no
	/// registration is submitted for it, while one already submitted is
	/// finished, recorded as owed to the product as soon as it lands, and
	/// noted in `commitment`.
	pub(in crate::runtime::signing_host) async fn allocate_statement_store_allowance(
		&self,
		allocation: ProductAllocation<'_>,
		policy: OnExistingAllowancePolicy,
		commitment: Option<&Commitment>,
	) -> Result<StatementStoreAllocation, AllowanceAllocationError> {
		let ProductAllocation { session, product_id, revision, .. } = allocation;
		let target = self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys.statement_allowance_key(product_id)?.public.to_bytes())
		})?;
		let period = self
			.ensure_statement_slot(
				allocation,
				target,
				policy,
				UndeliveredGrantKind::StatementStore,
				commitment,
			)
			.await?;
		self.track_renewal(
			session,
			product_id,
			revision,
			super::allowance_renewal::StatementRenewalTarget::ProductStatementAllowance {
				product_id: product_id.clone(),
			},
		)
		.await;
		allocation.require_revision(self)?;
		self.with_keys(session, |keys| {
			Ok(StatementStoreAllocation {
				secret: keys.statement_allowance_key(product_id)?.secret.to_bytes().to_vec(),
				period,
			})
		})
	}

	/// Register the product account itself without exporting its signing key.
	pub(in crate::runtime::signing_host) async fn allocate_product_statement_store_allowance(
		&self,
		allocation: ProductAllocation<'_>,
		derivation_index: api::DerivationIndex,
		policy: OnExistingAllowancePolicy,
		commitment: Option<&Commitment>,
	) -> Result<(), AllowanceAllocationError> {
		let ProductAllocation { session, product_id, revision, .. } = allocation;
		let target = self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys
				.product_keypair(&api::ProductAccountId {
					dot_ns_identifier: product_id.clone(),
					derivation_index: derivation_index.clone(),
				})?
				.public
				.to_bytes())
		})?;
		self.ensure_statement_slot(
			allocation,
			target,
			policy,
			UndeliveredGrantKind::ProductStatementStore {
				derivation_index: derivation_index.clone(),
			},
			commitment,
		)
		.await?;
		self.track_renewal(
			session,
			product_id,
			revision,
			super::allowance_renewal::StatementRenewalTarget::product_account(
				product_id,
				&derivation_index,
				target,
			),
		)
		.await;
		Ok(allocation.require_revision(self)?)
	}

	/// Keep a product allowance renewed in the background, as release 0.30
	/// does. A failed record leaves the allocation valid for this period; the
	/// product's next request records it again.
	async fn track_renewal(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		revision: u64,
		target: super::allowance_renewal::StatementRenewalTarget,
	) {
		// Unchecked test allowances hold no slot on chain to renew.
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return;
		}
		if let Err(reason) =
			self.track_product_renewal_for(session, product_id, revision, target).await
		{
			warn!(%product_id, %reason, "failed to record statement-store renewal target");
		}
	}

	/// Find or register the statement slot `target` holds for this period,
	/// fenced by the product `revision` the caller read.
	async fn ensure_statement_slot(
		&self,
		allocation: ProductAllocation<'_>,
		target: [u8; 32],
		policy: OnExistingAllowancePolicy,
		kind: UndeliveredGrantKind,
		commitment: Option<&Commitment>,
	) -> Result<u32, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, CollectionScanParams, PooledRegistrationParams, allocated_in,
			register_statement_account_pooled, scan_collections,
		};

		let ProductAllocation { session, product_id, revision, .. } = allocation;
		allocation.require_current(self)?;

		// Test signatures use real keys without claiming on-chain registration.
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return Ok(statement_allowance::slot::current_period(current_unix_secs()?));
		}
		let client =
			self.services.statement_store.chain_client("statement-store allowance").await?;
		let rpc = client.rpc();
		let chain = self.services.chain_context.get(&client).await?;
		let network_suffix = self.services.people_network_suffix(&client).await?;
		let period = statement_allowance::slot::current_period(current_unix_secs()?);
		let reuse_existing = matches!(policy, OnExistingAllowancePolicy::Ignore);

		// Hold through scan and submission so renewal cannot select the same slot.
		let _registration = self.renewal.registration_lock().lock().await;

		// Existing allocations need no proof or costly ring snapshot.
		let personhood = self.product_allowance_personhood(allocation).await?;
		let (sources, source_count) = personhood.sources();
		let scans = scan_collections(
			rpc,
			&chain.metadata,
			&sources[..source_count],
			&PersonhoodCollection::ALL,
			CollectionScanParams {
				network_suffix: &network_suffix,
				period,
				target: &target,
				reuse_existing,
			},
		)
		.await;
		// A withdrawal during the scan is a cancelled request, not a lost session.
		allocation.require_current(self)?;
		let scans = scans?;
		if let Some((collection, seq)) = allocated_in(&scans) {
			debug!(
				%product_id,
				period,
				seq,
				%collection,
				"statement-store allowance already allocated"
			);
			return Ok(period);
		}

		let memberships = personhood.memberships().await?;
		if memberships.is_empty() {
			return Err(AllowanceAllocationError::MissingPersonhoodMembership {
				resource: "statement-store",
			});
		}
		allocation.require_current(self)?;
		let require_authority = || allocation.require_current(self);
		let outcome = register_statement_account_pooled(
			rpc,
			&chain.metadata,
			client
				.extrinsic_target(&self.services.extrinsics)
				.with_authority(&require_authority),
			&scans,
			&memberships,
			PooledRegistrationParams {
				target: &target,
				period,
				network_suffix: &network_suffix,
				reuse_existing,
				// Only renewal may reclaim slots belonging to its own ledger.
				allow_eviction: false,
				protected: &[],
			},
		)
		.await?;
		match outcome {
			statement_allowance::RegistrationOutcome::Registered {
				block_hash,
				seq,
				ring_index,
				collection,
			} => {
				debug!(
					%product_id,
					%block_hash,
					seq,
					ring_index,
					%collection,
					"registered statement-store allowance"
				);
				self.commit_grant(allocation, kind, commitment).await;
			},
			statement_allowance::RegistrationOutcome::AlreadyAllocated { seq, collection } => {
				debug!(
					%product_id,
					seq,
					%collection,
					"statement-store allowance already allocated"
				);
			},
		}
		self.require_product_revision(session, product_id, revision)?;
		Ok(period)
	}

	/// Issue the product's Bulletin allowance key, with `call` observed as in
	/// [`Self::allocate_statement_store_allowance`].
	pub(super) async fn allocate_bulletin_allowance(
		&self,
		allocation: ProductAllocation<'_>,
		policy: OnExistingAllowancePolicy,
		commitment: Option<&Commitment>,
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, claim_long_term_storage, fetch_bulletin_allowance, wait_bulletin_authorization,
		};

		let ProductAllocation { session, product_id, .. } = allocation;
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return self.bulletin_secret(session, product_id);
		}
		let target = self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys.bulletin_allowance_key(product_id)?.public.to_bytes())
		})?;

		let bulletin_rpc = statement_allowance::rpc::RpcClient::new(
			self.services.bulletin.client("bulletin allowance").await.map_err(|source| {
				AllowanceAllocationError::ChainRpcClient {
					context: "bulletin allowance client",
					source,
				}
			})?,
		);
		let current_allowance = fetch_bulletin_allowance(&bulletin_rpc, &target).await?;
		allocation.require_current(self)?;
		if matches!(policy, OnExistingAllowancePolicy::Ignore) &&
			current_allowance.is_some_and(|allowance| allowance.available())
		{
			return self.bulletin_secret(session, product_id);
		}

		let people_client =
			self.services.statement_store.chain_client("bulletin allowance claim").await?;
		let people_rpc = people_client.rpc();
		let chain = self.services.chain_context.get(&people_client).await?;
		let network_suffix = self.services.people_network_suffix(&people_client).await?;
		let personhood = self.product_allowance_personhood(allocation).await?;
		// Prefer light membership so switching collections cannot reset the person's budget.
		let memberships = personhood.memberships().await?;
		let membership = memberships
			.iter()
			.find(|membership| membership.collection() == PersonhoodCollection::LitePeople)
			.or_else(|| memberships.first())
			.ok_or(AllowanceAllocationError::MissingPersonhoodMembership {
				resource: "Bulletin",
			})?;
		let period_duration =
			statement_allowance::slot::long_term_storage_period_duration(&chain.metadata)?;
		let period = statement_allowance::slot::current_long_term_storage_period(
			current_unix_secs()?,
			period_duration,
		)?;
		let require_authority = || allocation.require_current(self);
		let outcome = claim_long_term_storage(statement_allowance::LongTermStorageClaim {
			rpc: people_rpc,
			metadata: &chain.metadata,
			target_chain: people_client
				.extrinsic_target(&self.services.extrinsics)
				.with_authority(&require_authority),
			network_suffix: &network_suffix,
			target: &target,
			period,
			membership,
		})
		.await?;
		let statement_allowance::LongTermStorageOutcome::Claimed {
			block_hash,
			counter,
			ring_index,
		} = outcome;
		debug!(
			%product_id,
			%block_hash,
			counter,
			ring_index,
			"claimed Bulletin long-term storage allowance"
		);
		self.commit_grant(allocation, UndeliveredGrantKind::Bulletin, commitment).await;

		let authorization = wait_bulletin_authorization(
			&bulletin_rpc,
			&target,
			current_allowance,
			1,
			BULLETIN_AUTHORIZATION_WAIT,
		)
		.await?;
		debug!(
			%product_id,
			remained_size = authorization.remained_size,
			remained_transactions = authorization.remained_transactions,
			"Bulletin authorization visible"
		);
		allocation.require_revision(self)?;
		self.bulletin_secret(session, product_id)
	}

	fn bulletin_secret(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		self.with_keys(session, |keys| {
			Ok(keys.bulletin_allowance_key(product_id)?.secret.to_bytes().to_vec())
		})
	}

	/// Record, the moment a step's submission returns, that the chain holds a
	/// `kind` registration the product has not received, then let the next
	/// allocation read it.
	async fn commit_grant(
		&self,
		allocation: ProductAllocation<'_>,
		kind: UndeliveredGrantKind,
		commitment: Option<&Commitment>,
	) {
		if let Some(commitment) = commitment {
			self.mark_grant_undelivered(UndeliveredGrant::new(
				allocation.session,
				allocation.product_id.clone(),
				kind,
			))
			.await;
			commitment.commit();
		}
	}

	/// Claim an Asset Hub PGAS allowance for the product account `derivation_index`
	/// selects.
	///
	/// Unlike the statement-store and Bulletin allowances, this credits the product
	/// account itself rather than a dedicated `//allowance//…` account, and returns
	/// nothing: PGAS pre-warms a balance on an account the host already controls, so
	/// there is no key to hand back. `call` is observed as in
	/// [`Self::allocate_statement_store_allowance`].
	pub(in crate::runtime::signing_host) async fn allocate_smart_contract_allowance(
		&self,
		allocation: ProductAllocation<'_>,
		derivation_index: api::DerivationIndex,
		policy: OnExistingAllowancePolicy,
		commitment: Option<&Commitment>,
		preserve_partial: bool,
	) -> Result<(), AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{self, ChainClient, pgas};

		let ProductAllocation { session, product_id, .. } = allocation;
		allocation.require_current(self)?;
		// PGAS credits the product account the caller named.
		let target = self.with_keys(session, |keys| {
			keys.product_keypair(&api::ProductAccountId {
				dot_ns_identifier: product_id.clone(),
				derivation_index: derivation_index.clone(),
			})
			.map(|key| key.public.to_bytes())
		})?;

		let asset_hub_genesis = self.services.asset_hub_chain_genesis_hash();
		let asset_hub_client = ChainClient::new(
			statement_allowance::rpc::RpcClient::new(subxt_rpcs::RpcClient::new(
				self.services
					.chain
					.rpc_client("PGAS allowance", &asset_hub_genesis)
					.await
					.map_err(|source| AllowanceAllocationError::ChainRpcClient {
						context: "Asset Hub PGAS client",
						source,
					})?,
			)),
			asset_hub_genesis,
		);
		let asset_hub = self.services.chain_context.get(&asset_hub_client).await?;

		// Reusing a funded account preserves the person's daily slots. Recovery
		// also preserves the remainder of an existing grant rather than refilling it.
		if matches!(policy, OnExistingAllowancePolicy::Ignore) {
			let rpc = asset_hub_client.rpc();
			let funded = if preserve_partial {
				pgas::balance(rpc, &asset_hub.metadata, &target).await? > 0
			} else {
				pgas::holds_a_full_claim(rpc, &asset_hub.metadata, &target).await?
			};
			if funded {
				allocation.require_current(self)?;
				debug!(%product_id, "PGAS allowance already funded; leaving it alone");
				return Ok(());
			}
		}
		let network_suffix =
			statement_allowance::slot::read_network_suffix(asset_hub_client.rpc()).await?;

		let personhood = self.product_allowance_personhood(allocation).await?;
		// A PGAS claim uses the strongest available membership.
		let memberships = personhood.memberships().await?;
		let membership = strongest_membership(&memberships)?;

		allocation.require_current(self)?;
		let require_authority = || allocation.require_current(self);
		let outcome = pgas::claim_pgas(pgas::PgasClaim {
			asset_hub_rpc: asset_hub_client.rpc(),
			asset_hub_metadata: &asset_hub.metadata,
			asset_hub_target: asset_hub_client
				.extrinsic_target(&self.services.extrinsics)
				.with_authority(&require_authority),
			network_suffix: &network_suffix,
			target: &target,
			membership,
		})
		.await?;
		debug!(
			%product_id,
			day = outcome.day,
			slot_index = outcome.slot_index,
			ring_index = outcome.ring_index,
			block = %outcome.block_hash,
			"claimed PGAS allowance"
		);
		self.commit_grant(
			allocation,
			UndeliveredGrantKind::SmartContract { derivation_index },
			commitment,
		)
		.await;
		pgas::await_full_claim(
			asset_hub_client.rpc(),
			&asset_hub.metadata,
			&target,
			&outcome.block_hash,
		)
		.await?;
		Ok(allocation.require_revision(self)?)
	}
}

/// The first of `memberships`, which is the strongest when the caller asked
/// for `PersonhoodCollection::ALL`, since that lists the strongest
/// collection first. Fails when the person holds no membership, which a PGAS
/// claim needs.
pub fn strongest_membership<'m>(
	memberships: &'m [PersonhoodMembership<'m>],
) -> Result<&'m PersonhoodMembership<'m>, AllowanceAllocationError> {
	memberships
		.first()
		.ok_or(AllowanceAllocationError::MissingPersonhoodMembership { resource: "PGAS" })
}
