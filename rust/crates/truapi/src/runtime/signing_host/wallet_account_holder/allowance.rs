//! Wallet resource approval and allowance issuance.

use core::sync::atomic::{AtomicBool, Ordering};

use futures::{channel::oneshot, lock::OwnedMutexGuard};
use tracing::{debug, warn};
use truapi::{CallContext, latest as api};

use super::{UndeliveredGrant, UndeliveredGrantKind, WalletAccountHolder};
use crate::{
	chain_runtime::RuntimeFailure,
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::product_account::ProductAccountError,
	platform::{ProductId, StatementSlotReplacementReview, UserConfirmationReview},
	runtime::{
		allowances::current_unix_secs,
		authority::{
			AccountGrant, AccountHolder, AccountInvocation, Allowance, AuthorityError,
			AuthoritySession, AutoSigningKey, BulletinAllowanceKey, StatementStoreAllowanceKey,
		},
		authority_cancellation_error,
		statement_allowance::StatementAllowanceError,
		statement_store_rpc::StatementStoreRpcClientError,
	},
};

/// Leave the product runtime one minute to receive and process the SSO response
/// before its 300-second remote-authority deadline expires.
const BULLETIN_AUTHORIZATION_WAIT: std::time::Duration = std::time::Duration::from_mins(4);

/// Failure while deriving or allocating a Statement Store/Bulletin allowance.
#[derive(Debug, thiserror::Error)]
pub enum AllowanceAllocationError {
	/// Signing host session or authority state was unavailable.
	#[error("{0}")]
	Authority(#[from] AuthorityError),
	/// Product-account key derivation failed.
	#[error("{0}")]
	ProductAccount(#[from] ProductAccountError),
	/// Chain state, metadata, ring, slot, proof, or extrinsic allocation failed.
	#[error("{0}")]
	StatementAllowance(#[from] StatementAllowanceError),
	/// Runtime service could not open the required Statement Store RPC client.
	#[error("{0}")]
	StatementStoreRpcClient(#[from] StatementStoreRpcClientError),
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

/// Refuse to submit for a request withdrawn while the scans ran.
///
/// Checked right before each step's extrinsic, the point past which the
/// step finishes whether or not the request is still waiting: a withdrawal
/// seen here spends nothing, while a registration that reaches the chain is
/// recorded as owed to the product the moment its submission returns.
fn require_waiting(call: &CallContext) -> Result<(), AllowanceAllocationError> {
	match call.cancel().reason() {
		Some(reason) => Err(authority_cancellation_error(call, reason).into()),
		None => Ok(()),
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
#[derive(Default)]
pub struct Commitment {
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

/// One request for a statement slot: whose it is, the account and period it
/// is for, and the call and commitment it answers.
#[derive(Clone, Copy)]
struct StatementSlotClaim<'a> {
	session: &'a AuthoritySession,
	product_id: &'a ProductId,
	target: &'a [u8; 32],
	period: u32,
	reuse_existing: bool,
	call: &'a CallContext,
	commitment: &'a Commitment,
}

/// The account whose slot the runtime lets a claim replace, in a period with
/// no free slot.
struct ReplaceableSlot {
	holder: [u8; 32],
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
	/// `invocation`'s call is still waiting. The task holds the lock on the
	/// grant from reading what the product is owed until its registration is
	/// recorded at the commit point, so a request for the same product and
	/// resource arriving while another's registration is in flight waits for
	/// that outcome and decides its policy on it: a product owed the resource
	/// is served from what was registered instead of registering more, and a
	/// request withdrawn while it waits answers at once. Allocations of other
	/// grants run alongside. The step records what it registers as owed; only
	/// the end of a request that was not withdrawn settles that debt, in
	/// [`AccountHolder::allocate_grants`].
	pub(super) async fn allocate_resource_detached(
		&self,
		invocation: &AccountInvocation<'_>,
		product_id: &ProductId,
		resource: api::AllocatableResource,
		policy: OnExistingAllowancePolicy,
	) -> Result<IssuedGrant, AllowanceAllocationError> {
		let Some(kind) = UndeliveredGrantKind::of(&resource) else {
			let grant = self
				.allocate_resource(
					invocation.session,
					product_id,
					resource,
					policy,
					invocation.call,
					&Commitment::default(),
				)
				.await?;
			return Ok(IssuedGrant { grant, settles: false });
		};
		let owed = UndeliveredGrant::new(invocation.session, product_id.clone(), kind);
		let wallet = self.shared().ok_or(AuthorityError::Disconnected)?;
		let session = invocation.session.clone();
		let call = invocation.call.clone();
		let (deliver, delivered) = oneshot::channel();
		self.services.spawner.spawn(async move {
			let commitment =
				Commitment::holding(wallet.undelivered.allocation_lock(&owed).lock_owned().await);
			let outcome: Result<IssuedGrant, AllowanceAllocationError> = async {
				require_waiting(&call)?;
				let downgraded = matches!(policy, OnExistingAllowancePolicy::Increase) &&
					wallet.is_grant_undelivered(&owed).await;
				let policy = if downgraded { OnExistingAllowancePolicy::Ignore } else { policy };
				let grant = wallet
					.allocate_resource(&session, &owed.product_id, resource, policy, &call, &commitment)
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
		session: &AuthoritySession,
		product_id: &ProductId,
		resource: api::AllocatableResource,
		policy: OnExistingAllowancePolicy,
		call: &CallContext,
		commitment: &Commitment,
	) -> Result<AccountGrant, AllowanceAllocationError> {
		Ok(match resource {
			api::AllocatableResource::StatementStoreAllowance => {
				let allocation = self
					.allocate_statement_store_allowance(session, product_id, policy, call, commitment)
					.await?;
				AccountGrant::Allowance(Allowance::StatementStore {
					key: StatementStoreAllowanceKey::from_secret_bytes(allocation.secret)?,
					period: Some(allocation.period),
				})
			},
			api::AllocatableResource::BulletinAllowance => {
				let secret = self
					.allocate_bulletin_allowance(session, product_id, policy, call, commitment)
					.await?;
				AccountGrant::Allowance(Allowance::Bulletin(BulletinAllowanceKey::from_secret_bytes(
					secret,
				)?))
			},
			api::AllocatableResource::SmartContractAllowance(index) => {
				self.allocate_smart_contract_allowance(
					session,
					product_id,
					index,
					policy,
					call,
					commitment,
				)
				.await?;
				AccountGrant::SmartContract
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
	pub async fn allocate_statement_store_allowance(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		policy: OnExistingAllowancePolicy,
		call: &CallContext,
		commitment: &Commitment,
	) -> Result<StatementStoreAllocation, AllowanceAllocationError> {
		let target = self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys.statement_allowance_key(product_id)?.public.to_bytes())
		})?;
		let period = self
			.ensure_statement_slot(session, product_id, target, policy, call, commitment)
			.await?;
		self.with_keys(session, |keys| {
			Ok(StatementStoreAllocation {
				secret: keys.statement_allowance_key(product_id)?.secret.to_bytes().to_vec(),
				period,
			})
		})
	}

	/// Find or register the statement slot `target` holds for this period.
	///
	/// A slot another account holds is taken only after the user agrees to it:
	/// with no free slot left, and one the runtime lets `target` replace, the
	/// host confirms a [`StatementSlotReplacementReview`] first, and a refusal
	/// rejects the allocation.
	async fn ensure_statement_slot(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		target: [u8; 32],
		policy: OnExistingAllowancePolicy,
		call: &CallContext,
		commitment: &Commitment,
	) -> Result<u32, AllowanceAllocationError> {
		use super::allowance_renewal::StatementRenewalTarget;
		use crate::runtime::statement_allowance;

		// Test signatures use real keys without claiming on-chain registration.
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return Ok(statement_allowance::slot::current_period(current_unix_secs()?));
		}
		let period = statement_allowance::slot::current_period(current_unix_secs()?);
		let claim = StatementSlotClaim {
			session,
			product_id,
			target: &target,
			period,
			reuse_existing: matches!(policy, OnExistingAllowancePolicy::Ignore),
			call,
			commitment,
		};
		if let Some(replaceable) = self.claim_statement_slot(&claim, false).await? {
			let review =
				UserConfirmationReview::StatementSlotReplacement(StatementSlotReplacementReview {
					calling_product_id: product_id.clone(),
					current_holder: self.statement_slot_holder(session, &replaceable.holder).await,
				});
			let confirmed = crate::runtime::until_cancelled(
				call,
				self.services.platform.confirm_user_action(review),
			)
			.await?
			.map_err(AuthorityError::ConfirmationFailed)?;
			if !confirmed {
				return Err(AuthorityError::Rejected.into());
			}
			// The tables may have changed while the prompt was open, so the
			// second claim scans them again and takes a free slot if one appeared.
			self.claim_statement_slot(&claim, true).await?;
		}
		self.require_current_session(session)?;
		if let Err(reason) = self
			.track_statement_renewal_targets_for(
				session,
				vec![StatementRenewalTarget::ProductStatementAllowance {
					product_id: product_id.clone(),
				}],
			)
			.await
		{
			warn!(%product_id, %reason, "failed to record statement-store renewal target");
		}
		Ok(period)
	}

	/// Register `claim`'s target in a free slot, or with `replace` in the
	/// oldest slot the runtime lets it take once none is free.
	///
	/// Without `replace`, a period with no free slot answers with the slot a
	/// replacement would take, when the runtime allows one, and otherwise
	/// fails as exhausted. Nothing is returned once the target holds a slot.
	async fn claim_statement_slot(
		&self,
		claim: &StatementSlotClaim<'_>,
		replace: bool,
	) -> Result<Option<ReplaceableSlot>, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, CollectionScanParams, PooledRegistrationParams, StatementAllowanceError,
			allocated_in, collection::PersonhoodCollection, find_including_rings,
			register_statement_account_pooled, replacement_holder, scan_collections,
			slot::SlotError,
		};

		let StatementSlotClaim {
			session,
			product_id,
			target,
			period,
			reuse_existing,
			call,
			commitment,
		} = *claim;
		let client =
			self.services.statement_store.chain_client("statement-store allowance").await?;
		let rpc = client.rpc();
		let chain = self.services.chain_context.get(&client).await?;
		let network_suffix = self.services.people_network_suffix(&client).await?;

		// Hold through scan and submission so renewal cannot select the same slot.
		let _registration = self.renewal.registration_lock().lock().await;

		// Existing allocations need no proof or costly ring snapshot.
		let signer = self.personhood_signer(session).await?;
		let scans = scan_collections(
			rpc,
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			CollectionScanParams { network_suffix: &network_suffix, period, target, reuse_existing },
		)
		.await?;
		if let Some((collection, seq)) = allocated_in(&scans) {
			debug!(
				%product_id,
				period,
				seq,
				%collection,
				"statement-store allowance already allocated"
			);
			return Ok(None);
		}

		// Every ring back to index 0, because a membership that stopped being
		// re-included still proves against the ring that holds it.
		let memberships = find_including_rings(
			rpc,
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			u32::MAX,
		)
		.await?;
		if memberships.is_empty() {
			return Err(AllowanceAllocationError::MissingPersonhoodMembership {
				resource: "statement-store",
			});
		}
		self.require_current_session(session)?;
		require_waiting(call)?;
		let registered = register_statement_account_pooled(
			rpc,
			&chain.metadata,
			client.extrinsic_target(&self.services.extrinsics),
			&signer,
			&scans,
			&memberships,
			PooledRegistrationParams {
				target,
				period,
				network_suffix: &network_suffix,
				reuse_existing,
				allow_eviction: replace,
			},
		)
		.await;
		let outcome = match registered {
			Err(
				exhausted @ StatementAllowanceError::Slot(SlotError::NoFreeStatementStoreSlot {
					..
				}),
			) if !replace => {
				let holder =
					replacement_holder(rpc, &chain.metadata, &scans, &memberships, target).await?;
				return match holder {
					Some(holder) => Ok(Some(ReplaceableSlot { holder })),
					None => Err(exhausted.into()),
				};
			},
			registered => registered?,
		};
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
				self.commit_grant(
					session,
					product_id,
					UndeliveredGrantKind::StatementStore,
					commitment,
				)
				.await;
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
		Ok(None)
	}

	/// Issue the product's Bulletin allowance key, with `call` observed as in
	/// [`Self::allocate_statement_store_allowance`].
	pub async fn allocate_bulletin_allowance(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		policy: OnExistingAllowancePolicy,
		call: &CallContext,
		commitment: &Commitment,
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, claim_long_term_storage, collection::PersonhoodCollection,
			fetch_bulletin_allowance, find_including_rings, wait_bulletin_authorization,
		};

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
		let signer = self.personhood_signer(session).await?;
		// Prefer light membership so switching collections cannot reset the person's budget.
		let memberships = find_including_rings(
			people_rpc,
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			u32::MAX,
		)
		.await?;
		let membership = memberships
			.iter()
			.find(|membership| membership.collection == PersonhoodCollection::LitePeople)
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
		self.require_current_session(session)?;
		require_waiting(call)?;
		let outcome = claim_long_term_storage(statement_allowance::LongTermStorageClaim {
			rpc: people_rpc,
			metadata: &chain.metadata,
			target_chain: people_client.extrinsic_target(&self.services.extrinsics),
			signer: &signer,
			network_suffix: &network_suffix,
			target: &target,
			period,
			ring: membership,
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
		self.commit_grant(session, product_id, UndeliveredGrantKind::Bulletin, commitment).await;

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
		session: &AuthoritySession,
		product_id: &ProductId,
		kind: UndeliveredGrantKind,
		commitment: &Commitment,
	) {
		self.mark_grant_undelivered(UndeliveredGrant::new(session, product_id.clone(), kind)).await;
		commitment.commit();
	}

	/// Claim an Asset Hub PGAS allowance for the product account `derivation_index`
	/// selects.
	///
	/// Unlike the statement-store and Bulletin allowances, this credits the product
	/// account itself rather than a dedicated `//allowance//…` account, and returns
	/// nothing: PGAS pre-warms a balance on an account the host already controls, so
	/// there is no key to hand back. `call` is observed as in
	/// [`Self::allocate_statement_store_allowance`].
	pub async fn allocate_smart_contract_allowance(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		derivation_index: api::DerivationIndex,
		policy: OnExistingAllowancePolicy,
		call: &CallContext,
		commitment: &Commitment,
	) -> Result<(), AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, ChainClient, collection::PersonhoodCollection, find_including_rings, pgas,
		};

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

		// Reusing a funded account preserves the person's daily claim slots.
		if matches!(policy, OnExistingAllowancePolicy::Ignore) &&
			pgas::holds_a_full_claim(asset_hub_client.rpc(), &asset_hub.metadata, &target)
				.await?
		{
			debug!(%product_id, "PGAS allowance already funded; leaving it alone");
			return Ok(());
		}
		let network_suffix =
			statement_allowance::slot::read_network_suffix(asset_hub_client.rpc()).await?;

		let people_client =
			self.services.statement_store.chain_client("PGAS allowance ring").await?;
		let people_rpc = people_client.rpc();
		let people = self.services.chain_context.get(&people_client).await?;

		let signer = self.personhood_signer(session).await?;
		// A PGAS claim uses the strongest available membership.
		let membership = find_including_rings(
			people_rpc,
			&people.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			u32::MAX,
		)
		.await?
		.into_iter()
		.next()
		.ok_or(AllowanceAllocationError::MissingPersonhoodMembership { resource: "PGAS" })?;

		self.require_current_session(session)?;
		require_waiting(call)?;
		let outcome = pgas::claim_pgas(pgas::PgasClaim {
			asset_hub_rpc: asset_hub_client.rpc(),
			asset_hub_metadata: &asset_hub.metadata,
			asset_hub_target: asset_hub_client.extrinsic_target(&self.services.extrinsics),
			people_rpc,
			people_metadata: &people.metadata,
			signer: &signer,
			network_suffix: &network_suffix,
			target: &target,
			ring: &membership,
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
			session,
			product_id,
			UndeliveredGrantKind::SmartContract { derivation_index },
			commitment,
		)
		.await;
		Ok(())
	}
}
