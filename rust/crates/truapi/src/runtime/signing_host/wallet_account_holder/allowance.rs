//! Wallet resource approval and allowance issuance.

mod backup;

pub use backup::BackupError;
use core::sync::atomic::{AtomicBool, Ordering};

use futures::{channel::oneshot, lock::OwnedMutexGuard};
use tracing::{debug, warn};
use truapi::{CallContext, latest as api};

use super::{UndeliveredGrant, UndeliveredGrantKind, WalletAccountHolder};
use crate::{
	chain_runtime::RuntimeFailure,
	host_internal::sso_messages::OnExistingAllowancePolicy,
	host_logic::product_account::ProductAccountError,
	platform::ProductId,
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

/// A product's statement-store allowance key, and the period it holds a slot in.
pub struct StatementStoreAllocation {
	/// sr25519 secret of the product's allowance account.
	pub secret: Vec<u8>,
	/// Allowance period the slot was found or claimed in.
	pub period: u32,
}

/// Which Bulletin allowance account to allocate, and for how large a store.
struct BulletinAllowanceAccount<'a> {
	/// Hard junctions from the wallet root to the allowance account.
	junctions: &'a [&'a str],
	/// What the account serves, for the log.
	label: &'a str,
	/// Bytes the next store needs: an existing authorization that cannot
	/// hold them does not count as available.
	size: u64,
}

/// The product request a Bulletin allowance claim serves: its call, observed
/// up to the claim, and the grant the claim commits.
struct BulletinGrant<'a> {
	product_id: &'a ProductId,
	call: &'a CallContext,
	commitment: &'a Commitment,
}

/// A notification claim's period and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationClaim {
	/// Notification period: the UTC day the claim is for.
	pub period: u32,
	/// What the claim did.
	pub outcome: crate::runtime::statement_allowance::NotificationAccountOutcome,
}

/// A product-account claim: the account, the period and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatementAccountClaim {
	/// The product account the claim is for.
	pub account: [u8; 32],
	/// Statement Store allowance period: the UTC day the claim is for.
	pub period: u32,
	/// What the claim did.
	pub outcome: crate::runtime::statement_allowance::StatementAccountOutcome,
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
		use crate::runtime::statement_allowance::{
			self, CollectionScanParams, PooledRegistrationParams, allocated_in,
			collection::PersonhoodCollection, find_including_rings,
			register_statement_account_pooled, scan_collections,
		};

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
		let signer = self.personhood_signer(session).await?;
		let scans = scan_collections(
			rpc,
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			CollectionScanParams {
				network_suffix: &network_suffix,
				period,
				target: &target,
				reuse_existing,
			},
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
			return Ok(period);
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
		let outcome = register_statement_account_pooled(
			rpc,
			&chain.metadata,
			client.extrinsic_target(&self.services.extrinsics),
			&signer,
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
		self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys.require_served(product_id)?)
		})?;
		self.allocate_bulletin_allowance_at(
			session,
			BulletinAllowanceAccount {
				junctions: &["allowance", "bulletin", product_id.as_str()],
				label: product_id.as_str(),
				size: 1,
			},
			policy,
			Some(BulletinGrant { product_id, call, commitment }),
		)
		.await
	}

	/// Issue the Bulletin allowance key at `account`'s path, claiming long-term
	/// storage for it unless `policy` keeps an authorization that can already
	/// store `account.size` bytes. A product's `grant` is committed once the
	/// claim is in.
	async fn allocate_bulletin_allowance_at(
		&self,
		session: &AuthoritySession,
		account: BulletinAllowanceAccount<'_>,
		policy: OnExistingAllowancePolicy,
		grant: Option<BulletinGrant<'_>>,
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, claim_long_term_storage, collection::PersonhoodCollection,
			fetch_bulletin_allowance, find_including_rings, wait_bulletin_authorization,
		};

		let BulletinAllowanceAccount { junctions, label, size } = account;
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return self.bulletin_secret(session, junctions);
		}
		let target = self.with_keys::<_, AllowanceAllocationError>(session, |keys| {
			Ok(keys.entropy.derive_sr25519_hard_path(junctions)?.public.to_bytes())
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
			current_allowance.is_some_and(|allowance| allowance.can_store(size))
		{
			return self.bulletin_secret(session, junctions);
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
		if let Some(grant) = &grant {
			require_waiting(grant.call)?;
		}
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
			label,
			%block_hash,
			counter,
			ring_index,
			"claimed Bulletin long-term storage allowance"
		);
		if let Some(grant) = grant {
			self.commit_grant(
				session,
				grant.product_id,
				UndeliveredGrantKind::Bulletin,
				grant.commitment,
			)
			.await;
		}

		let authorization = wait_bulletin_authorization(
			&bulletin_rpc,
			&target,
			current_allowance,
			size,
			BULLETIN_AUTHORIZATION_WAIT,
		)
		.await?;
		debug!(
			label,
			remained_size = authorization.remained_size,
			remained_transactions = authorization.remained_transactions,
			"Bulletin authorization visible"
		);
		self.bulletin_secret(session, junctions)
	}

	/// Register `target` as a notification statement account for the current
	/// period, proving the wallet's personhood, or only validate the claim.
	///
	/// Host only: the host derives and holds `target` and signs its one
	/// statement, so no secret crosses here. Asking again for an account that
	/// already holds this period's registration claims nothing.
	pub async fn claim_notification_account(
		&self,
		session: &AuthoritySession,
		target: [u8; 32],
		submission: crate::runtime::statement_allowance::ClaimSubmission,
	) -> Result<NotificationClaim, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, NotificationAccountOutcome, collection::PersonhoodCollection,
			find_including_rings,
		};

		// One claim at a time, from the target's lookup to its confirmation, so
		// two never take a slot each for what one would have served.
		let _claiming = self.notification_claims.lock().await;
		self.require_current_session(session)?;
		let client = self.services.statement_store.chain_client("notification account").await?;
		let rpc = client.rpc();
		let period = statement_allowance::slot::current_period(current_unix_secs()?);
		if let Some(seq) =
			statement_allowance::notification_registration_in(rpc, &target, period).await?
		{
			self.require_current_session(session)?;
			return Ok(NotificationClaim {
				period,
				outcome: NotificationAccountOutcome::AlreadyRegistered { seq },
			});
		}
		let chain = self.services.chain_context.get(&client).await?;
		let network_suffix = statement_allowance::slot::read_network_suffix(rpc).await?;
		let signer = self.personhood_signer(session).await?;
		let memberships = find_including_rings(
			rpc,
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			u32::MAX,
		)
		.await?;
		if memberships.is_empty() {
			self.require_current_session(session)?;
			return Err(AllowanceAllocationError::MissingPersonhoodMembership {
				resource: "notification",
			});
		}
		let outcome = statement_allowance::claim_notification_account(
			statement_allowance::NotificationAccountClaim {
				rpc,
				metadata: &chain.metadata,
				target_chain: client.extrinsic_target(&self.services.extrinsics),
				signer: &signer,
				network_suffix: &network_suffix,
				target: &target,
				period,
				memberships: &memberships,
				submission,
			},
		)
		.await?;
		debug!(period, ?outcome, "notification account claim");
		// A claim submitted before the session ended stays on chain; only its
		// answer is withheld from a session that is gone.
		self.require_current_session(session)?;
		Ok(NotificationClaim { period, outcome })
	}

	/// The public key of `product_id`'s own account at `Raw(index)`: the
	/// account `statementStore.createProof` signs with for that product and
	/// index.
	pub fn product_statement_account(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		index: [u8; 32],
	) -> Result<[u8; 32], AuthorityError> {
		self.with_keys(session, |keys| {
			keys.product_keypair(&api::ProductAccountId {
				dot_ns_identifier: product_id.clone(),
				derivation_index: api::DerivationIndex::Raw(index),
			})
			.map(|keypair| keypair.public.to_bytes())
		})
	}

	/// Give `product_id`'s own account at `Raw(index)` a general Statement Store
	/// slot of the wallet's personhood for the current period, or with
	/// [`ClaimSubmission::ValidateOnly`] only ask the runtime whether it would
	/// accept the claim.
	///
	/// The host derives the account itself, from the session's root and the
	/// product id it names, so a caller can fund only that product's accounts and
	/// never an arbitrary one. The product signs with it through
	/// `statementStore.createProof`; no secret crosses here. A live slot is never
	/// replaced, and the account is not added to the renewal ledger: the host
	/// asks again in each period it posts in.
	///
	/// [`ClaimSubmission::ValidateOnly`]: crate::runtime::statement_allowance::ClaimSubmission::ValidateOnly
	pub async fn claim_product_statement_account(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		index: [u8; 32],
		submission: crate::runtime::statement_allowance::ClaimSubmission,
	) -> Result<StatementAccountClaim, AllowanceAllocationError> {
		let account = self.product_statement_account(session, product_id, index)?;
		self.claim_statement_account_for(session, account, product_id.as_str(), submission)
			.await
	}

	/// Give `account`, which the wallet derived itself, a general Statement
	/// Store slot of the wallet's personhood for the current period, reusing a
	/// slot it already holds, or only validate the claim. `label` names what the
	/// account serves in the log.
	async fn claim_statement_account_for(
		&self,
		session: &AuthoritySession,
		account: [u8; 32],
		label: &str,
		submission: crate::runtime::statement_allowance::ClaimSubmission,
	) -> Result<StatementAccountClaim, AllowanceAllocationError> {
		use crate::runtime::statement_allowance::{
			self, CollectionScanParams, StatementAccountOutcome, allocated_in,
			collection::PersonhoodCollection, find_including_rings, scan_collections,
		};

		// Held from the scan to the confirmation, so neither another claim nor an
		// on-demand allocation selects the same slot.
		let _registration = self.renewal.registration_lock().lock().await;
		self.require_current_session(session)?;
		let client = self.services.statement_store.chain_client("statement account").await?;
		let rpc = client.rpc();
		let chain = self.services.chain_context.get(&client).await?;
		let network_suffix = statement_allowance::slot::read_network_suffix(rpc).await?;
		let period = statement_allowance::slot::current_period(current_unix_secs()?);
		let signer = self.personhood_signer(session).await?;
		let collections = PersonhoodCollection::ALL;
		// Every collection first: a slot the account holds in any of them is
		// reused, with no ring looked up and nothing proved.
		let scans = scan_collections(
			rpc,
			&chain.metadata,
			&signer,
			&collections,
			CollectionScanParams {
				network_suffix: &network_suffix,
				period,
				target: &account,
				reuse_existing: true,
			},
		)
		.await?;
		if let Some((collection, seq)) = allocated_in(&scans) {
			self.require_current_session(session)?;
			return Ok(StatementAccountClaim {
				account,
				period,
				outcome: StatementAccountOutcome::AlreadyAllocated { seq, collection },
			});
		}
		let memberships =
			find_including_rings(rpc, &chain.metadata, &signer, &collections, u32::MAX).await?;
		if memberships.is_empty() {
			self.require_current_session(session)?;
			return Err(AllowanceAllocationError::MissingPersonhoodMembership {
				resource: "statement account",
			});
		}
		let outcome = statement_allowance::claim_statement_account(
			statement_allowance::StatementAccountClaim {
				rpc,
				metadata: &chain.metadata,
				target_chain: client.extrinsic_target(&self.services.extrinsics),
				signer: &signer,
				network_suffix: &network_suffix,
				target: &account,
				period,
				collections: &collections,
				scans: &scans,
				memberships: &memberships,
				submission,
			},
		)
		.await?;
		debug!(label, period, ?outcome, "statement account claim");
		// A claim submitted before the session ended stays on chain; only its
		// answer is withheld from a session that is gone.
		self.require_current_session(session)?;
		Ok(StatementAccountClaim { account, period, outcome })
	}

	fn bulletin_secret(
		&self,
		session: &AuthoritySession,
		junctions: &[&str],
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		self.with_keys(session, |keys| {
			Ok(keys.entropy.derive_sr25519_hard_path(junctions)?.secret.to_bytes().to_vec())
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
