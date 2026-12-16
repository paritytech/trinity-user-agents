//! Wallet-owned allowance renewal ledger and chain operations.
//!
//! The ledger records which accounts this signing host promised to keep
//! allowed, as derivation recipes where possible so entries stay valid when
//! the host rotates to a new root entropy. A pass resolves them against the
//! active wallet and runs the chain-pure pass in `statement_allowance::renewal`.

use crate::{
	host_logic::product_account::ProductAccountError,
	platform::{CoreStorage, CoreStorageKey, ProductId, StatementSlotHolder},
	runtime::{
		authority::{AccountHolder, AuthorityError, AuthoritySession},
		statement_allowance::StatementAllowanceError,
		statement_store_rpc::StatementStoreRpcClientError,
	},
};
use futures::lock::Mutex;
use parity_scale_codec::{Decode, Encode};
use tracing::warn;
#[cfg(not(target_arch = "wasm32"))]
use tracing::{debug, info};

#[cfg(not(target_arch = "wasm32"))]
use super::PersonhoodCollection;
use super::{WalletAccountHolder, WalletKeys};
#[cfg(not(target_arch = "wasm32"))]
use crate::runtime::{
	allowances::current_unix_secs,
	statement_allowance::{
		self, fetch_metadata, find_including_rings,
		renewal::{
			RenewalChainContext, ResolvedRenewalTarget, StatementRenewalOutcome,
			StatementRenewalReport, TargetRenewalStatus, renew_targets,
		},
	},
};
use truapi::latest::GenericError;

/// Failure reading renewal targets or preparing a statement-store renewal pass.
#[derive(Debug, thiserror::Error)]
pub enum StatementRenewalError {
	/// The wallet that began the operation is no longer the active one.
	#[error(transparent)]
	Authority(#[from] AuthorityError),
	/// A tracked account could not be derived.
	#[error(transparent)]
	ProductAccount(#[from] ProductAccountError),
	/// The chain could not be opened for a renewal pass.
	#[error(transparent)]
	RpcClient(#[from] StatementStoreRpcClientError),
	/// Chain state or allowance preparation failed.
	#[error(transparent)]
	Allowance(#[from] StatementAllowanceError),
	/// The persisted targets could not be read.
	#[error("renewal ledger read failed: {0}")]
	ReadLedger(#[source] GenericError),
	/// The persisted targets could not be written.
	#[error("renewal ledger write failed: {0}")]
	WriteLedger(#[source] GenericError),
	/// Persisted targets are not valid SCALE values.
	#[error("invalid persisted renewal targets: {0}")]
	DecodeLedger(#[from] parity_scale_codec::Error),
	/// Bytes after a complete target list make the ledger invalid.
	#[error("invalid persisted renewal targets: trailing bytes")]
	TrailingLedgerBytes,
	/// Renewal requires a personhood membership for its allowance proof.
	#[error(
		"signing account is not a member of any personhood ring; cannot renew statement-store allowances"
	)]
	MissingPersonhoodMembership,
}

impl From<StatementRenewalError> for GenericError {
	fn from(error: StatementRenewalError) -> Self {
		Self { reason: error.to_string() }
	}
}

/// A statement account or derivation recipe the wallet keeps renewed.
#[derive(Clone, derive_more::Debug, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StatementRenewalTarget {
	/// `//allowance//statement-store//{product_id}` from the active root entropy.
	ProductStatementAllowance {
		/// Product the allowance account belongs to.
		product_id: ProductId,
	},
	/// `//wallet//sso` from the active root entropy.
	WalletSso,
	/// A fixed account, e.g. a pairing peer's device statement key.
	Account {
		/// Account to keep allowed.
		#[debug("{}", crate::logging::Account::new(account_id))]
		account_id: [u8; 32],
		/// Human-readable name used in logs and reports.
		label: String,
	},
}

/// Renewal recipes follow the active wallet; fixed accounts belong to their recorded owner.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct TrackedStatementRenewalTarget {
	/// The account, or the recipe for one, that the host promised to renew.
	pub target: StatementRenewalTarget,
	/// Root public key that promised a raw account id. A recipe carries none
	/// and resolves under whichever identity is active.
	pub owner: Option<[u8; 32]>,
}

impl TrackedStatementRenewalTarget {
	/// Record `target` under `owner`, which only raw account ids retain.
	fn new(target: StatementRenewalTarget, owner: [u8; 32]) -> Self {
		let owner = match &target {
			StatementRenewalTarget::Account { .. } => Some(owner),
			StatementRenewalTarget::ProductStatementAllowance { .. } |
			StatementRenewalTarget::WalletSso => None,
		};
		Self { target, owner }
	}

	/// Whether this entry belongs to the identity rooted at `owner`.
	#[cfg(not(target_arch = "wasm32"))]
	fn is_owned_by(&self, owner: [u8; 32]) -> bool {
		self.owner.is_none_or(|recorded| recorded == owner)
	}
}

/// Shared wallet coordination for on-demand allowance issuance and renewal.
#[derive(Default)]
pub struct RenewalState {
	/// Serializes slot registrations between the renewal pass and on-demand
	/// allocation so both cannot race for the same free slot.
	registration_lock: Mutex<()>,
	/// Serializes read-modify-write cycles on the ledger so a concurrent
	/// allocation cannot drop another's entry.
	ledger_lock: Mutex<()>,
	/// The most recent pass, so a host that drives the in-process loop can read
	/// what it achieved. The loop computes a report on every tick and has no
	/// caller to hand it to, and exhaustion is the outcome a host most needs to
	/// act on. A blocking lock rather than an async one: every use is a clone or
	/// a store with no await in between.
	#[cfg(not(target_arch = "wasm32"))]
	last_report: std::sync::Mutex<Option<StatementRenewalReport>>,
}

impl RenewalState {
	/// Serialize registration scans with competing issuers.
	pub fn registration_lock(&self) -> &Mutex<()> {
		&self.registration_lock
	}

	fn ledger_lock(&self) -> &Mutex<()> {
		&self.ledger_lock
	}

	/// Record the pass a host has not seen the return value of.
	#[cfg(not(target_arch = "wasm32"))]
	fn record_report(&self, report: &StatementRenewalReport) {
		if let Ok(mut last) = self.last_report.lock() {
			*last = Some(report.clone());
		}
	}

	/// The most recent pass the loop ran. `None` until one has run, which a host
	/// should read as "not yet" rather than as healthy.
	#[cfg(not(target_arch = "wasm32"))]
	fn last_report(&self) -> Option<StatementRenewalReport> {
		self.last_report.lock().ok().and_then(|last| last.clone())
	}
}

/// The persisted renewal state.
///
/// Encoded as the entry list, followed by `renewed` only when it is non-empty,
/// so a ledger written before products had a renewal history still decodes.
#[derive(Debug, Default, PartialEq, Eq)]
struct Ledger {
	/// Promised targets, in track order.
	entries: Vec<TrackedStatementRenewalTarget>,
	/// The last period each product target held a slot in after a pass.
	renewed: Vec<(ProductId, u32)>,
}

impl Ledger {
	fn to_bytes(&self) -> Vec<u8> {
		let mut blob = self.entries.encode();
		if !self.renewed.is_empty() {
			self.renewed.encode_to(&mut blob);
		}
		blob
	}

	fn from_bytes(blob: &[u8]) -> Result<Self, StatementRenewalError> {
		let mut input = blob;
		let entries = Vec::<TrackedStatementRenewalTarget>::decode(&mut input)?;
		let renewed = if input.is_empty() {
			Vec::new()
		} else {
			Vec::<(ProductId, u32)>::decode(&mut input)?
		};
		if !input.is_empty() {
			return Err(StatementRenewalError::TrailingLedgerBytes);
		}
		Ok(Self { entries, renewed })
	}
}

/// Discard an unreadable ledger; later allocations rebuild it.
async fn read_ledger(
	storage: &(impl CoreStorage + ?Sized),
) -> Result<Ledger, StatementRenewalError> {
	let Some(blob) = storage
		.read_core_storage(CoreStorageKey::StatementRenewalTargets)
		.await
		.map_err(StatementRenewalError::ReadLedger)?
	else {
		return Ok(Ledger::default());
	};
	match Ledger::from_bytes(&blob) {
		Ok(ledger) => Ok(ledger),
		Err(reason) => {
			warn!(%reason, "discarding an undecodable renewal ledger");
			Ok(Ledger::default())
		},
	}
}

async fn write_ledger(
	storage: &(impl CoreStorage + ?Sized),
	ledger: &Ledger,
) -> Result<(), StatementRenewalError> {
	storage
		.write_core_storage(CoreStorageKey::StatementRenewalTargets, ledger.to_bytes())
		.await
		.map_err(StatementRenewalError::WriteLedger)
}

/// Stable labels identify pruned entries even without an active wallet.
#[cfg(not(target_arch = "wasm32"))]
fn target_label(target: &StatementRenewalTarget) -> String {
	match target {
		StatementRenewalTarget::ProductStatementAllowance { product_id } => {
			format!("product:{product_id}")
		},
		StatementRenewalTarget::WalletSso => "wallet-sso".to_string(),
		StatementRenewalTarget::Account { label, .. } => label.clone(),
	}
}

#[cfg(not(target_arch = "wasm32"))]
fn resolve_target(
	keys: &WalletKeys,
	target: &StatementRenewalTarget,
) -> Result<ResolvedRenewalTarget, StatementRenewalError> {
	let label = target_label(target);
	match target {
		StatementRenewalTarget::ProductStatementAllowance { product_id } => {
			let pair = keys.statement_allowance_key(product_id)?;
			Ok(ResolvedRenewalTarget { label, account_id: pair.public.to_bytes() })
		},
		StatementRenewalTarget::WalletSso => {
			let pair = keys.identity_keypair()?;
			Ok(ResolvedRenewalTarget { label, account_id: pair.public.to_bytes() })
		},
		StatementRenewalTarget::Account { account_id, .. } => {
			Ok(ResolvedRenewalTarget { label, account_id: *account_id })
		},
	}
}

impl WalletAccountHolder {
	/// Keep an allocation's renewal record bound to its original wallet.
	pub async fn track_statement_renewal_targets_for(
		&self,
		session: &AuthoritySession,
		targets: Vec<StatementRenewalTarget>,
	) -> Result<(), StatementRenewalError> {
		let _guard = self.renewal.ledger_lock().lock().await;
		self.require_current_session(session)?;
		let mut ledger = read_ledger(self.services.platform.as_ref()).await?;
		self.require_current_session(session)?;
		let mut changed = false;
		for target in targets {
			let entry = TrackedStatementRenewalTarget::new(target, session.public_key);
			if !ledger.entries.contains(&entry) {
				ledger.entries.push(entry);
				changed = true;
			}
		}
		if changed {
			write_ledger(self.services.platform.as_ref(), &ledger).await?;
			self.require_current_session(session)?;
		}
		Ok(())
	}

	/// What `account_id` is to `session`'s wallet, according to the ledger.
	///
	/// An account the ledger does not resolve to, or a ledger that cannot be
	/// read, is [`StatementSlotHolder::Unknown`].
	pub(super) async fn statement_slot_holder(
		&self,
		session: &AuthoritySession,
		account_id: &[u8; 32],
	) -> StatementSlotHolder {
		let entries = {
			let _guard = self.renewal.ledger_lock().lock().await;
			match read_ledger(self.services.platform.as_ref()).await {
				Ok(ledger) => ledger.entries,
				Err(reason) => {
					warn!(%reason, "could not read the renewal ledger to name a slot's holder");
					return StatementSlotHolder::Unknown;
				},
			}
		};
		self.with_keys::<_, AuthorityError>(session, |keys| {
			Ok(entries
				.iter()
				.filter(|entry| entry.owner.is_none_or(|owner| owner == session.public_key))
				.find_map(|entry| holder_tracked_as(keys, &entry.target, account_id)))
		})
		.ok()
		.flatten()
		.unwrap_or(StatementSlotHolder::Unknown)
	}
}

/// The holder `target` describes, when it resolves to `account_id` under `keys`.
fn holder_tracked_as(
	keys: &WalletKeys,
	target: &StatementRenewalTarget,
	account_id: &[u8; 32],
) -> Option<StatementSlotHolder> {
	match target {
		StatementRenewalTarget::ProductStatementAllowance { product_id } => {
			let account = keys.statement_allowance_key(product_id).ok()?.public.to_bytes();
			(keys.stack.serves(product_id) && account == *account_id)
				.then(|| StatementSlotHolder::Product { product_id: product_id.clone() })
		},
		StatementRenewalTarget::WalletSso => {
			let account = keys.identity_keypair().ok()?.public.to_bytes();
			(account == *account_id).then_some(StatementSlotHolder::Wallet)
		},
		StatementRenewalTarget::Account { account_id: tracked, label } => (tracked == account_id)
			.then(|| StatementSlotHolder::TrackedAccount { label: label.clone() }),
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl WalletAccountHolder {
	/// Record `targets` in the ledger under the active identity.
	pub async fn track_statement_renewal_targets(
		&self,
		targets: Vec<StatementRenewalTarget>,
	) -> Result<(), StatementRenewalError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		self.track_statement_renewal_targets_for(&session, targets).await
	}

	/// List tracked entries without requiring wallet unlock.
	pub async fn statement_renewal_targets(
		&self,
	) -> Result<Vec<TrackedStatementRenewalTarget>, StatementRenewalError> {
		let _guard = self.renewal.ledger_lock().lock().await;
		Ok(read_ledger(self.services.platform.as_ref()).await?.entries)
	}

	/// Identify which fixed ledger entries belong to the active wallet.
	pub fn statement_renewal_owner_key(&self) -> Result<[u8; 32], StatementRenewalError> {
		Ok(self.current_session().ok_or(AuthorityError::Disconnected)?.public_key)
	}

	/// Stop renewing one fixed statement account for the active identity.
	pub async fn untrack_statement_renewal_account(
		&self,
		account_id: &[u8; 32],
	) -> Result<bool, StatementRenewalError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		let _guard = self.renewal.ledger_lock().lock().await;
		self.require_current_session(&session)?;
		let mut ledger = read_ledger(self.services.platform.as_ref()).await?;
		self.require_current_session(&session)?;
		let original_len = ledger.entries.len();
		ledger.entries.retain(|entry| {
			entry.owner != Some(session.public_key) ||
				!matches!(
					&entry.target,
					StatementRenewalTarget::Account {
						account_id: existing,
						..
					} if existing == account_id
				)
		});
		if ledger.entries.len() == original_len {
			return Ok(false);
		}
		write_ledger(self.services.platform.as_ref(), &ledger).await?;
		self.require_current_session(&session)?;
		Ok(true)
	}

	/// One renewal pass: resolve the ledger against the active session and renew
	/// every target for the current period.
	pub async fn renew_statement_allowances(
		&self,
	) -> Result<StatementRenewalReport, StatementRenewalError> {
		let session = self.current_session().ok_or(AuthorityError::Disconnected)?;
		let period = statement_allowance::slot::current_period(current_unix_secs()?);
		let (targets, pruned, renewed) = self.owned_targets(&session).await?;
		let (targets, resolved): (Vec<_>, Vec<_>) = self
			.with_keys::<_, AuthorityError>(&session, |keys| Ok(resolve_targets(keys, &targets)))?
			.into_iter()
			.unzip();
		if resolved.is_empty() {
			return Ok(StatementRenewalReport {
				period,
				outcomes: Vec::new(),
				pruned,
				slots_exhausted: false,
			});
		}

		let signer = self.personhood_signer(&session).await?;
		// The pooled client, so the extrinsic's birth block and its submission
		// reach the same node.
		let client = self
			.services
			.statement_store
			.chain_client("statement-allowance renewal")
			.await?;
		let rpc = client.rpc();
		let metadata = fetch_metadata(rpc).await?;
		let network_suffix = self.services.people_network_suffix(&client).await?;
		// Every ring back to index 0, because a membership that stopped being
		// re-included still proves against the ring that holds it.
		let memberships =
			find_including_rings(rpc, &metadata, &signer, &PersonhoodCollection::ALL, u32::MAX)
				.await?;
		if memberships.is_empty() {
			return Err(StatementRenewalError::MissingPersonhoodMembership);
		}
		let context = RenewalChainContext {
			rpc,
			metadata: &metadata,
			target_chain: client.extrinsic_target(&self.services.extrinsics),
			network_suffix: &network_suffix,
			signer: &signer,
			collections: &PersonhoodCollection::ALL,
			memberships: &memberships,
		};
		self.require_current_session(&session)?;
		let order = renewal_order(&targets, &renewed);
		let ordered: Vec<_> = order.iter().map(|&index| resolved[index].clone()).collect();
		let mut report =
			renew_targets(&context, period, &ordered, self.renewal.registration_lock()).await;
		report.outcomes = in_ledger_order(&order, report.outcomes);
		report.pruned = pruned;
		if let Err(reason) = self
			.record_renewed(&session, period, renewed_products(&targets, &report.outcomes))
			.await
		{
			warn!(%reason, "could not record which products were renewed");
		}
		Ok(report)
	}

	/// Renew the active wallet and record the periodic pass result.
	pub async fn renewal_tick(&self) {
		if self.current_session().is_none() {
			debug!("skipping statement-store renewal tick; no active session");
			return;
		}
		absorb_tick(&self.renewal, self.renew_statement_allowances().await);
	}

	/// Most recent result from the host's periodic renewal loop.
	pub fn last_statement_renewal_report(&self) -> Option<StatementRenewalReport> {
		self.renewal.last_report()
	}

	/// The ledger targets `session`'s wallet promised, dropping any it did not,
	/// with the products' last renewed periods.
	///
	/// An entry promised by a different identity would consume this one's slots for
	/// an account it never promised, so it is removed rather than skipped — the cost
	/// is paid once per identity change instead of on every tick. The ledger is only
	/// rewritten when something was actually dropped, and never once `session` is
	/// no longer the active wallet, so a stale pass cannot prune entries a newer
	/// wallet tracked.
	///
	/// The lock covers the read as well as the write, because this is a
	/// read-modify-write of the whole ledger: reading outside it lets a tracking
	/// call land in the gap and be overwritten by a view that predates it, leaving
	/// that account tracked nowhere and never renewed again.
	///
	/// The labels are logged here rather than only returned. Every step between this
	/// and the report can fail, and `renewal_tick` does not read the report at all,
	/// so the log is the one place a prune is recorded unconditionally.
	async fn owned_targets(
		&self,
		session: &AuthoritySession,
	) -> Result<
		(Vec<StatementRenewalTarget>, Vec<String>, Vec<(ProductId, u32)>),
		StatementRenewalError,
	> {
		let _guard = self.renewal.ledger_lock().lock().await;
		self.require_current_session(session)?;
		let mut ledger = read_ledger(self.services.platform.as_ref()).await?;
		self.require_current_session(session)?;
		let (owned, foreign): (Vec<_>, Vec<_>) = core::mem::take(&mut ledger.entries)
			.into_iter()
			.partition(|entry| entry.is_owned_by(session.public_key));
		let pruned: Vec<String> = foreign.iter().map(|entry| target_label(&entry.target)).collect();
		ledger.entries = owned;
		if !foreign.is_empty() {
			warn!(dropped = ?pruned, "pruning renewal targets promised by a previous identity");
			write_ledger(self.services.platform.as_ref(), &ledger).await?;
		}
		Ok((ledger.entries.into_iter().map(|entry| entry.target).collect(), pruned, ledger.renewed))
	}

	/// Record that `products` held a slot in `period`, for the next pass's order.
	///
	/// Nothing is written once `session` is no longer the active wallet, so a
	/// stale pass cannot overwrite what a newer wallet tracked.
	async fn record_renewed(
		&self,
		session: &AuthoritySession,
		period: u32,
		products: Vec<ProductId>,
	) -> Result<(), StatementRenewalError> {
		let _guard = self.renewal.ledger_lock().lock().await;
		self.require_current_session(session)?;
		let mut ledger = read_ledger(self.services.platform.as_ref()).await?;
		self.require_current_session(session)?;
		if !note_renewed(&mut ledger.renewed, period, products) {
			return Ok(());
		}
		write_ledger(self.services.platform.as_ref(), &ledger).await
	}
}

/// Set each of `products` to `period` in `renewed`; whether anything changed.
#[cfg(not(target_arch = "wasm32"))]
fn note_renewed(
	renewed: &mut Vec<(ProductId, u32)>,
	period: u32,
	products: Vec<ProductId>,
) -> bool {
	let mut changed = false;
	for product_id in products {
		match renewed.iter_mut().find(|(id, _)| *id == product_id) {
			Some((_, last)) if *last == period => {},
			Some((_, last)) => {
				*last = period;
				changed = true;
			},
			None => {
				renewed.push((product_id, period));
				changed = true;
			},
		}
	}
	changed
}

/// Indices of `targets` in the order a pass renews them.
///
/// Wallet and device targets come first, since pairing depends on them. Products
/// follow by the last period they held a slot in, never-renewed first, so the free
/// slots of a full period go to the products that have waited longest. Ties keep
/// ledger order.
#[cfg(not(target_arch = "wasm32"))]
fn renewal_order(targets: &[&StatementRenewalTarget], renewed: &[(ProductId, u32)]) -> Vec<usize> {
	// `None` for a non-product sorts before every product, and a product's
	// `Some(None)` (never renewed) before any `Some(Some(period))`.
	let last_renewed = |target: &StatementRenewalTarget| match target {
		StatementRenewalTarget::ProductStatementAllowance { product_id } => {
			Some(renewed.iter().find(|(id, _)| id == product_id).map(|&(_, period)| period))
		},
		StatementRenewalTarget::WalletSso | StatementRenewalTarget::Account { .. } => None,
	};
	let mut order: Vec<usize> = (0..targets.len()).collect();
	order.sort_by_key(|&index| last_renewed(targets[index]));
	order
}

/// Put items produced in `order` back at the ledger positions it names.
#[cfg(not(target_arch = "wasm32"))]
fn in_ledger_order<T>(order: &[usize], items: Vec<T>) -> Vec<T> {
	let mut placed: Vec<(usize, T)> = order.iter().copied().zip(items).collect();
	placed.sort_by_key(|&(index, _)| index);
	placed.into_iter().map(|(_, item)| item).collect()
}

/// Products in `targets` that hold a slot this period, per the paired outcomes.
#[cfg(not(target_arch = "wasm32"))]
fn renewed_products(
	targets: &[&StatementRenewalTarget],
	outcomes: &[StatementRenewalOutcome],
) -> Vec<ProductId> {
	targets
		.iter()
		.zip(outcomes)
		.filter_map(|(target, outcome)| match (target, &outcome.status) {
			(
				StatementRenewalTarget::ProductStatementAllowance { product_id },
				TargetRenewalStatus::Registered { .. } |
				TargetRenewalStatus::AlreadyAllocated { .. },
			) => Some(product_id.clone()),
			_ => None,
		})
		.collect()
}

/// Skip unusable entries so they cannot prevent renewal of other targets.
///
/// An entry for a product this stack does not serve belongs to another network
/// the host may switch back to, so it is skipped without a warning and stays in
/// the ledger.
#[cfg(not(target_arch = "wasm32"))]
fn resolve_targets<'a>(
	keys: &WalletKeys,
	targets: &'a [StatementRenewalTarget],
) -> Vec<(&'a StatementRenewalTarget, ResolvedRenewalTarget)> {
	targets
		.iter()
		.filter(|target| match target {
			StatementRenewalTarget::ProductStatementAllowance { product_id } => {
				keys.stack.serves(product_id)
			},
			StatementRenewalTarget::WalletSso | StatementRenewalTarget::Account { .. } => true,
		})
		.filter_map(|target| match resolve_target(keys, target) {
			Ok(resolved) => Some((target, resolved)),
			Err(reason) => {
				warn!(?target, %reason, "skipping an unresolvable renewal target");
				None
			},
		})
		.collect()
}

/// Preserve the last completed pass when a later tick fails.
#[cfg(not(target_arch = "wasm32"))]
fn absorb_tick(
	state: &RenewalState,
	result: Result<StatementRenewalReport, StatementRenewalError>,
) {
	match result {
		Ok(report) => {
			if report.slots_exhausted {
				warn!(period = report.period, "statement-store renewal hit slot exhaustion");
			} else {
				info!(
					period = report.period,
					targets = report.outcomes.len(),
					"statement-store renewal pass complete"
				);
			}
			state.record_report(&report);
		},
		// A tick that could not run leaves the previous pass readable rather than
		// replacing it with nothing: "the last thing we know" beats "no idea".
		Err(reason) => warn!(%reason, "statement-store renewal tick failed"),
	}
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
