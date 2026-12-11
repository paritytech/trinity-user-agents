//! Bulletin allowance targets and renewal lists the wallet keeps for products.
//!
//! A product with a target is one the person approved recurring claims for.
//! The wallet claims for the product's allowance account until its Bulletin
//! authorization provides what a request or a renewal needs, at most the
//! target in one People period, and submits one prepaid renewal for each
//! listed item in every retention period of its data.
//!
//! [`WalletAccountHolder::allocate_bulletin_target`] serves a target request,
//! [`WalletAccountHolder::update_renewal_list`] changes a list, and
//! [`WalletAccountHolder::keep_bulletin_data_renewed`] runs the renewal pass for
//! as long as a wallet session lasts.

use core::time::Duration;
use std::sync::Weak;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use futures::{lock::Mutex, pin_mut};
use parity_scale_codec::{Decode, DecodeAll, Encode};
use tracing::{debug, info, warn};
use truapi::{CallContext, latest as api};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use super::{
	WalletAccountHolder, WalletPersonhoodSigner,
	allowance::{AllowanceAllocationError, require_waiting},
};
use crate::{
	host_internal::{bulletin::BulletinCall, sso_messages::AutoRenewChange},
	platform::{CoreStorageKey, ProductId},
	runtime::{
		allowances::current_unix_secs,
		authority::{
			AccountHolder, AuthorityError, AuthoritySession, BulletinAllowanceKey, TargetReview,
		},
		statement_allowance::{
			self, ChainClient, ChainContext, LongTermStorageClaim, StatementAllowanceError,
			StoredData, claim_long_term_storage,
			collection::PersonhoodCollection,
			fetch_bulletin_state, find_including_rings,
			ring::RingParams,
			rpc::RpcClient,
			slot::{self, SlotError},
		},
	},
	wake::WakeSignal,
};

/// How long a round of claims may take to show on Bulletin. The claims are on
/// the People chain by then, so only their XCM to Bulletin is left.
const CLAIMS_WAIT: Duration = Duration::from_mins(4);

/// Pause between two reads of an authorization that waits for claims.
const CLAIMS_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// How long one prepaid renewal may take from signing to inclusion.
const RENEWAL_SUBMIT_TIMEOUT: Duration = Duration::from_mins(2);

/// How often a running wallet looks for due renewals when no list changes.
/// Bulletin keeps data for 14 days after its last store or renewal, so an
/// hourly pass leaves nearly the whole retention period to renew in.
const RENEWAL_PASS_INTERVAL: Duration = Duration::from_hours(1);

/// Wallet coordination for Bulletin targets, claims and renewals.
#[derive(Default)]
pub struct BulletinRenewalState {
	/// Serializes read-modify-write cycles on the stored records, so a
	/// concurrent change cannot drop another's.
	records_lock: Mutex<()>,
	/// Serializes rounds of claims, so two of them do not claim for one need.
	claims_lock: Mutex<()>,
	/// Serializes renewal passes, so two of them do not submit one renewal.
	pass_lock: Mutex<()>,
	/// Wakes the running pass loop when a renewal list or a target changes.
	wake: WakeSignal,
}

/// What one pass over the renewal lists did.
#[derive(Default, PartialEq)]
pub struct BulletinRenewalReport {
	/// Prepaid renewals Bulletin accepted.
	pub renewed: u32,
	/// Due renewals the product's claims could not pay for.
	pub unpaid: u32,
	/// Due renewals Bulletin did not accept.
	pub failed: u32,
}

/// What the wallet keeps about Bulletin targets.
#[derive(Debug, Clone, Default, PartialEq, Encode, Decode)]
struct BulletinRecords {
	/// What one claim last added to the caps of an authorization. The People
	/// chain does not say what a claim grants, so the wallet measures it. A
	/// person's claims grant the same whatever product they are for.
	grant: Option<api::BulletinAmount>,
	/// One entry per product with a target.
	products: Vec<ProductRenewals>,
}

impl BulletinRecords {
	fn product(&self, product_id: &ProductId) -> Option<&ProductRenewals> {
		self.products.iter().find(|record| record.product_id == *product_id)
	}

	fn product_mut(&mut self, product_id: &ProductId) -> Option<&mut ProductRenewals> {
		self.products.iter_mut().find(|record| record.product_id == *product_id)
	}

	/// The claims all targets may still make in `period`, with `requested` in
	/// place of the target of its product.
	///
	/// Without a measured grant a target counts one claim, the claim that
	/// measures it.
	fn claims_still_needed(&self, requested: &ProductRenewals, period: u32) -> u32 {
		let others =
			self.products.iter().filter(|record| record.product_id != requested.product_id);
		others.chain([requested]).fold(0, |needed, record| {
			needed.saturating_add(record.claims_left(period, self.grant.as_ref()))
		})
	}
}

/// What the wallet keeps for one product with a Bulletin allowance target.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
struct ProductRenewals {
	product_id: ProductId,
	/// The target the person approved.
	target: api::BulletinAmount,
	/// Data for which the product turned auto-renew on.
	items: Vec<api::AutoRenewItem>,
	/// People period `claims` counts for.
	period: u32,
	/// Claims the wallet made for the product in `period`.
	claims: u32,
}

impl ProductRenewals {
	fn new(product_id: ProductId, target: api::BulletinAmount) -> Self {
		Self { product_id, target, items: Vec::new(), period: 0, claims: 0 }
	}

	/// Apply `change` to the list, all of it or none.
	///
	/// Data is added only while the list, with it, has at most
	/// [`api::RENEWAL_LIST_MAX_ITEMS`] items whose sizes are at most the
	/// target's bytes.
	fn apply(
		&mut self,
		change: &AutoRenewChange,
	) -> Result<(), api::RemotePreimageSetAutoRenewError> {
		use api::RemotePreimageSetAutoRenewError as Error;

		if change.item_count() > api::RENEWAL_LIST_MAX_ITEMS {
			return Err(Error::TooManyKeys);
		}
		let list = change.applied_to(&self.items);
		if list.len() > self.items.len() {
			if list.len() > api::RENEWAL_LIST_MAX_ITEMS {
				return Err(Error::ListFull);
			}
			if listed_bytes(&list) > self.target.bytes {
				return Err(Error::TargetExceeded);
			}
		}
		self.items = list;
		Ok(())
	}

	/// How many more claims the target allows in `period` when one claim
	/// grants `grant`.
	///
	/// The claims of one People period grant at most the target, in whole
	/// claims. Until a claim was measured nothing says what one grants, so a
	/// single claim finds out.
	fn claims_left(&self, period: u32, grant: Option<&api::BulletinAmount>) -> u32 {
		let made = if self.period == period { self.claims } else { 0 };
		match grant {
			None => u32::from(made == 0 && !is_zero(&self.target)),
			Some(grant) => {
				claims_for(&self.target, grant).map_or(0, |budget| budget.saturating_sub(made))
			},
		}
	}

	fn count_claim(&mut self, period: u32) {
		if self.period != period {
			self.period = period;
			self.claims = 0;
		}
		self.claims = self.claims.saturating_add(1);
	}
}

/// What the allowance account's authorization has to provide before the
/// wallet stops claiming.
enum Need {
	/// Caps of at least this amount, which is how an authorization covers a
	/// target.
	Caps(api::BulletinAmount),
	/// Bytes and transactions that prepaid renewals have not used yet.
	RenewalRoom(api::BulletinAmount),
}

impl Need {
	/// What `state` lacks for this need, zero in both dimensions when it is
	/// met. An account without an authorization provides nothing.
	fn missing(&self, state: &api::BulletinState) -> api::BulletinAmount {
		let provided = match (self, &state.authorization) {
			(_, None) => api::BulletinAmount { bytes: 0, transactions: 0 },
			(Self::Caps(_), Some(authorization)) => authorization.caps.clone(),
			(Self::RenewalRoom(_), Some(authorization)) => renewal_room(authorization),
		};
		let (Self::Caps(needed) | Self::RenewalRoom(needed)) = self;
		api::BulletinAmount {
			bytes: needed.bytes.saturating_sub(provided.bytes),
			transactions: needed.transactions.saturating_sub(provided.transactions),
		}
	}
}

/// What an authorization has left for prepaid renewals. Bulletin counts the
/// bytes of renewals apart from the bytes of submissions, and transactions
/// together.
fn renewal_room(authorization: &api::BulletinAuthorization) -> api::BulletinAmount {
	api::BulletinAmount {
		bytes: authorization.caps.bytes.saturating_sub(authorization.renewed_bytes),
		transactions: authorization.caps.transactions.saturating_sub(authorization.transactions),
	}
}

/// Bytes the renewals of `items` take from an authorization in each retention
/// period.
fn listed_bytes(items: &[api::AutoRenewItem]) -> u64 {
	items.iter().fold(0, |bytes, item| bytes.saturating_add(item.size))
}

fn is_zero(amount: &api::BulletinAmount) -> bool {
	amount.bytes == 0 && amount.transactions == 0
}

/// Claims that provide `amount` when one claim grants `grant`: the larger of
/// two quotients, bytes over the grant's bytes and transactions over the
/// grant's transactions, each rounded up.
///
/// `None` when the grant has nothing of a dimension the amount needs.
fn claims_for(amount: &api::BulletinAmount, grant: &api::BulletinAmount) -> Option<u32> {
	let quotient = |needed: u64, granted: u64| {
		if needed == 0 {
			return Some(0);
		}
		(granted != 0).then(|| needed.div_ceil(granted))
	};
	let by_bytes = quotient(amount.bytes, grant.bytes)?;
	let by_transactions = quotient(u64::from(amount.transactions), u64::from(grant.transactions))?;
	u32::try_from(by_bytes.max(by_transactions)).ok()
}

/// What each of `count` claims added to the caps, from the authorization
/// before and after them. `None` when the caps did not grow by a whole grant.
///
/// A claim adds to an authorization that has not expired and leaves its expiry
/// alone, so another expiry means the claims created a new authorization,
/// whose caps come from them alone.
fn measured_grant(
	before: &api::BulletinState,
	after: &api::BulletinState,
	count: u32,
) -> Option<api::BulletinAmount> {
	let after = after.authorization.as_ref()?;
	let (bytes_before, transactions_before) = match &before.authorization {
		Some(before) if before.expires_at == after.expires_at => {
			(before.caps.bytes, before.caps.transactions)
		},
		Some(_) | None => (0, 0),
	};
	let grant = api::BulletinAmount {
		bytes: after.caps.bytes.saturating_sub(bytes_before).checked_div(u64::from(count))?,
		transactions: after
			.caps
			.transactions
			.saturating_sub(transactions_before)
			.checked_div(count)?,
	};
	(!is_zero(&grant)).then_some(grant)
}

/// A listed item Bulletin stores without a prepaid renewal.
#[derive(Debug, PartialEq)]
struct DueRenewal {
	content_hash: [u8; 32],
	/// Size Bulletin stores, which the renewal takes from the authorization.
	size: u64,
}

/// What the renewals of `due` take from an authorization.
fn renewal_cost(due: &[DueRenewal]) -> api::BulletinAmount {
	api::BulletinAmount {
		bytes: due.iter().fold(0, |bytes, renewal| bytes.saturating_add(renewal.size)),
		transactions: u32::try_from(due.len()).unwrap_or(u32::MAX),
	}
}

/// The renewals of `due` that `room` pays for, taken in list order, and how
/// many it does not pay for.
fn payable(due: Vec<DueRenewal>, room: &api::BulletinAmount) -> (Vec<DueRenewal>, u32) {
	let mut bytes = room.bytes;
	let mut transactions = room.transactions;
	let mut unpaid: u32 = 0;
	let mut paid = Vec::new();
	for renewal in due {
		if renewal.size <= bytes && transactions > 0 {
			bytes -= renewal.size;
			transactions -= 1;
			paid.push(renewal);
		} else {
			unpaid = unpaid.saturating_add(1);
		}
	}
	(paid, unpaid)
}

/// What a long-term storage claim needs from the People chain.
struct ClaimContext<'wallet> {
	people: ChainClient,
	chain: ChainContext,
	network_suffix: Vec<u8>,
	signer: WalletPersonhoodSigner<'wallet>,
	membership: RingParams,
	period: u32,
}

impl WalletAccountHolder {
	/// What the wallet needs before it serves `target` for the product.
	///
	/// Nothing for the active target. A target that raises the active one, or
	/// a first target, is not available when the claims that every target,
	/// this one included, may still make in the current People period exceed
	/// the person's unused claims. Any other change needs the person's
	/// approval.
	pub async fn review_bulletin_target(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		target: &api::BulletinAmount,
	) -> Result<TargetReview, AllowanceAllocationError> {
		let records = self.read_bulletin_records(session).await?;
		let active = records.product(product_id);
		if active.is_some_and(|active| active.target == *target) {
			return Ok(TargetReview::Approved);
		}
		let raises = active.is_none_or(|active| {
			target.bytes > active.target.bytes || target.transactions > active.target.transactions
		});
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return Ok(TargetReview::NeedsApproval);
		}
		if raises && !is_zero(target) {
			let context = self.claim_context(session).await?;
			let mut requested = active
				.cloned()
				.unwrap_or_else(|| ProductRenewals::new(product_id.clone(), target.clone()));
			requested.target = target.clone();
			let needed = records.claims_still_needed(&requested, context.period);
			if needed > self.unused_claims(&context).await? {
				return Ok(TargetReview::NotAvailable);
			}
		}
		Ok(TargetReview::NeedsApproval)
	}

	/// Make `target` the product's active target and claim until the
	/// authorization of its allowance account covers it.
	///
	/// The target stays the active one when a claim fails, so a repeated
	/// request claims only what is missing. No claim starts once `call`, the
	/// request the claims answer, is withdrawn, and the claims made before
	/// that remain. Returns the allowance key.
	pub async fn allocate_bulletin_target(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		target: api::BulletinAmount,
		call: &CallContext,
	) -> Result<Vec<u8>, AllowanceAllocationError> {
		self.update_bulletin_records(session, |records| match records.product_mut(product_id) {
			Some(record) => record.target = target.clone(),
			None => records.products.push(ProductRenewals::new(product_id.clone(), target.clone())),
		})
		.await?;
		#[cfg(feature = "test-host")]
		if self.resource_controls.grants_allowances_unchecked() {
			return self.bulletin_secret(session, product_id);
		}
		self.claim_until(session, product_id, &Need::Caps(target), Some(call)).await?;
		// A higher target can pay for renewals the old one could not.
		self.bulletin_renewals.wake.wake();
		self.bulletin_secret(session, product_id)
	}

	/// Whether the product has an active target, which is then its only way
	/// to claims.
	pub async fn has_bulletin_target(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<bool, AllowanceAllocationError> {
		let records = self.read_bulletin_records(session).await?;
		Ok(records.product(product_id).is_some())
	}

	/// Add data to the product's renewal list, or remove it.
	///
	/// Claims nothing and submits nothing: the next pass renews what the list
	/// then names. A product without a target has no list to add to.
	pub async fn update_renewal_list(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		change: AutoRenewChange,
	) -> Result<(), api::RemotePreimageSetAutoRenewError> {
		let mut outcome = match change {
			AutoRenewChange::On { .. } => Err(api::RemotePreimageSetAutoRenewError::NoTarget),
			AutoRenewChange::Off { .. } => Ok(()),
		};
		self.update_bulletin_records(session, |records| {
			if let Some(record) = records.product_mut(product_id) {
				outcome = record.apply(&change);
			}
		})
		.await
		.map_err(AuthorityError::from)?;
		if outcome.is_ok() {
			self.bulletin_renewals.wake.wake();
		}
		outcome
	}

	/// The data for which the product turned auto-renew on.
	pub async fn product_renewal_list(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<Vec<api::AutoRenewItem>, AllowanceAllocationError> {
		let records = self.read_bulletin_records(session).await?;
		Ok(records
			.product(product_id)
			.map(|record| record.items.clone())
			.unwrap_or_default())
	}

	/// Submit the prepaid renewals that are due on every product's renewal
	/// list.
	///
	/// For each product, reads from Bulletin which listed items it stores
	/// without a prepaid renewal, claims what their renewals need and the
	/// authorization lacks, within the product's target, and submits one
	/// renewal per item the authorization pays for. A product whose pass
	/// fails is logged and does not stop the others.
	pub async fn renew_bulletin_data(
		&self,
		session: &AuthoritySession,
	) -> Result<BulletinRenewalReport, AllowanceAllocationError> {
		let _pass = self.bulletin_renewals.pass_lock.lock().await;
		let records = self.read_bulletin_records(session).await?;
		let mut report = BulletinRenewalReport::default();
		for record in records.products.iter().filter(|record| !record.items.is_empty()) {
			self.require_current_session(session)?;
			if let Err(error) = self.renew_product(session, record, &mut report).await {
				warn!(product_id = %record.product_id, %error, "Bulletin renewal pass failed for a product");
			}
		}
		Ok(report)
	}

	/// Run a renewal pass now, after every change of a renewal list or a
	/// target, and every [`RENEWAL_PASS_INTERVAL`], until `session` is
	/// replaced or the wallet is dropped.
	///
	/// Holds the wallet only while a pass runs, so the loop does not keep a
	/// torn-down host alive.
	pub async fn keep_bulletin_data_renewed(wallet: Weak<Self>, session: AuthoritySession) {
		use futures::{FutureExt, StreamExt};

		let Some(mut wakes) =
			wallet.upgrade().map(|wallet| wallet.bulletin_renewals.wake.subscribe())
		else {
			return;
		};
		loop {
			{
				let Some(wallet) = wallet.upgrade() else {
					return;
				};
				if wallet.require_current_session(&session).is_err() {
					return;
				}
				match wallet.renew_bulletin_data(&session).await {
					Ok(report) if report == BulletinRenewalReport::default() => {},
					Ok(report) => info!(
						renewed = report.renewed,
						unpaid = report.unpaid,
						failed = report.failed,
						"Bulletin renewal pass complete"
					),
					Err(reason) => warn!(%reason, "Bulletin renewal pass failed"),
				}
			}
			let wake = wakes.next().fuse();
			let interval = futures_timer::Delay::new(RENEWAL_PASS_INTERVAL).fuse();
			pin_mut!(wake, interval);
			futures::select! {
				_ = wake => {},
				() = interval => {},
			}
		}
	}

	async fn renew_product(
		&self,
		session: &AuthoritySession,
		record: &ProductRenewals,
		report: &mut BulletinRenewalReport,
	) -> Result<(), AllowanceAllocationError> {
		let bulletin = self.bulletin_rpc().await?;
		let mut due = Vec::new();
		for item in &record.items {
			// A key that is no content hash names nothing Bulletin stores.
			let Ok(content_hash) = <[u8; 32]>::try_from(item.key.as_slice()) else {
				continue;
			};
			match StoredData::fetch(&bulletin, &content_hash).await? {
				Some(stored) if !stored.prepaid_renewal => {
					due.push(DueRenewal { content_hash, size: stored.size });
				},
				// Renewed already for the next retention period, or expired.
				Some(_) | None => {},
			}
		}
		if due.is_empty() {
			return Ok(());
		}

		let need = Need::RenewalRoom(renewal_cost(&due));
		let state = match self.claim_until(session, &record.product_id, &need, None).await {
			Ok(state) => state,
			// The claims do not pay for every renewal. The ones the
			// authorization pays for are still submitted.
			Err(
				error @ (AllowanceAllocationError::TargetExhausted { .. } |
				AllowanceAllocationError::StatementAllowance(
					StatementAllowanceError::Slot(SlotError::NoFreeLongTermStorageSlot { .. }),
				)),
			) => {
				debug!(product_id = %record.product_id, %error, "claims do not cover every due renewal");
				let account = self.bulletin_account(session, &record.product_id)?;
				fetch_bulletin_state(&bulletin, &account).await?
			},
			Err(error) => return Err(error),
		};
		let room = state
			.authorization
			.as_ref()
			.map_or(api::BulletinAmount { bytes: 0, transactions: 0 }, renewal_room);
		let (paid, unpaid) = payable(due, &room);
		report.unpaid = report.unpaid.saturating_add(unpaid);

		let allowance = BulletinAllowanceKey::from_secret_bytes(
			self.bulletin_secret(session, &record.product_id)?,
		)?;
		let cx = CallContext::default();
		for renewal in paid {
			self.require_current_session(session)?;
			let deadline = Instant::now() + RENEWAL_SUBMIT_TIMEOUT;
			let call = BulletinCall::Renew { content_hash: renewal.content_hash };
			match self.services.bulletin.submit(&cx, deadline, &allowance, call).await {
				Ok(_) => report.renewed = report.renewed.saturating_add(1),
				Err(error) => {
					warn!(product_id = %record.product_id, %error, "Bulletin did not accept a prepaid renewal");
					report.failed = report.failed.saturating_add(1);
				},
			}
		}
		Ok(())
	}

	/// Claim for the product's allowance account until its authorization
	/// provides `need`, and return the authorization that does.
	///
	/// Claims at most what the product's target leaves for the current People
	/// period, and fails `TargetExhausted` when that is not enough. Fails as
	/// the claim does when the person has no unused claim left.
	async fn claim_until(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
		need: &Need,
		call: Option<&CallContext>,
	) -> Result<api::BulletinState, AllowanceAllocationError> {
		let _claims = self.bulletin_renewals.claims_lock.lock().await;
		let account = self.bulletin_account(session, product_id)?;
		let bulletin = self.bulletin_rpc().await?;
		let mut state = fetch_bulletin_state(&bulletin, &account).await?;
		if is_zero(&need.missing(&state)) {
			return Ok(state);
		}
		let context = self.claim_context(session).await?;
		loop {
			let missing = need.missing(&state);
			if is_zero(&missing) {
				return Ok(state);
			}
			let records = self.read_bulletin_records(session).await?;
			let record =
				records.product(product_id).ok_or(AllowanceAllocationError::NoBulletinTarget)?;
			let wanted = match &records.grant {
				Some(grant) => claims_for(&missing, grant).unwrap_or(0),
				None => 1,
			};
			let count = wanted.min(record.claims_left(context.period, records.grant.as_ref()));
			if count == 0 {
				return Err(AllowanceAllocationError::TargetExhausted { period: context.period });
			}
			for _ in 0..count {
				if let Some(call) = call {
					require_waiting(call)?;
				}
				self.claim_once(session, &context, &account).await?;
				self.update_bulletin_records(session, |records| {
					if let Some(record) = records.product_mut(product_id) {
						record.count_claim(context.period);
					}
				})
				.await?;
			}
			let claimed =
				wait_for_claims(&bulletin, &account, &state, count, records.grant.as_ref()).await;
			// A round that did not show in time may mean a claim grants less
			// than it did. Forgetting the grant stops further claims in this
			// People period, and the next period measures it again.
			let grant = match &claimed {
				Ok(claimed) => measured_grant(&state, claimed, count),
				Err(_) => None,
			};
			self.update_bulletin_records(session, |records| records.grant = grant).await?;
			state = claimed?;
		}
	}

	async fn claim_once(
		&self,
		session: &AuthoritySession,
		context: &ClaimContext<'_>,
		account: &[u8; 32],
	) -> Result<(), AllowanceAllocationError> {
		self.require_current_session(session)?;
		let statement_allowance::LongTermStorageOutcome::Claimed { block_hash, counter, .. } =
			claim_long_term_storage(LongTermStorageClaim {
				rpc: context.people.rpc(),
				metadata: &context.chain.metadata,
				target_chain: context.people.extrinsic_target(&self.services.extrinsics),
				signer: &context.signer,
				network_suffix: &context.network_suffix,
				target: account,
				period: context.period,
				ring: &context.membership,
			})
			.await?;
		debug!(%block_hash, counter, period = context.period, "claimed Bulletin long-term storage for a target");
		Ok(())
	}

	/// The claims the person has not made in the current People period.
	async fn unused_claims(
		&self,
		context: &ClaimContext<'_>,
	) -> Result<u32, AllowanceAllocationError> {
		Ok(slot::count_free_long_term_storage_counters(
			context.people.rpc(),
			&context.chain.metadata,
			&context.signer,
			context.membership.collection,
			&context.network_suffix,
			context.period,
		)
		.await?)
	}

	/// The People chain client, the membership the claims are made with, and
	/// the current People period.
	///
	/// The full-person membership is used when the person has one, and the
	/// lite one otherwise.
	async fn claim_context<'wallet>(
		&'wallet self,
		session: &'wallet AuthoritySession,
	) -> Result<ClaimContext<'wallet>, AllowanceAllocationError> {
		let people =
			self.services.statement_store.chain_client("bulletin allowance target").await?;
		let chain = self.services.chain_context.get(&people).await?;
		let network_suffix = self.services.people_network_suffix(&people).await?;
		let signer = self.personhood_signer(session).await?;
		let mut memberships = find_including_rings(
			people.rpc(),
			&chain.metadata,
			&signer,
			&PersonhoodCollection::ALL,
			u32::MAX,
		)
		.await?;
		let full = memberships
			.iter()
			.position(|membership| membership.collection == PersonhoodCollection::People);
		let membership = match full {
			Some(index) => memberships.swap_remove(index),
			None => memberships.into_iter().next().ok_or(
				AllowanceAllocationError::MissingPersonhoodMembership { resource: "Bulletin" },
			)?,
		};
		let period = slot::current_long_term_storage_period(
			current_unix_secs()?,
			slot::long_term_storage_period_duration(&chain.metadata)?,
		)?;
		Ok(ClaimContext { people, chain, network_suffix, signer, membership, period })
	}

	/// The product's Bulletin allowance account.
	pub fn bulletin_account(
		&self,
		session: &AuthoritySession,
		product_id: &ProductId,
	) -> Result<[u8; 32], AllowanceAllocationError> {
		self.with_keys(session, |keys| {
			Ok(keys.bulletin_allowance_key(product_id)?.public.to_bytes())
		})
	}

	async fn bulletin_rpc(&self) -> Result<RpcClient, AllowanceAllocationError> {
		let client =
			self.services.bulletin.client("bulletin renewals").await.map_err(|source| {
				AllowanceAllocationError::ChainRpcClient {
					context: "bulletin renewals client",
					source,
				}
			})?;
		Ok(RpcClient::new(client))
	}

	/// The stored records of the wallet `session` runs under.
	///
	/// Unreadable records are discarded: a product requests its target and
	/// turns auto-renew on again, as on a new device.
	async fn read_bulletin_records(
		&self,
		session: &AuthoritySession,
	) -> Result<BulletinRecords, AllowanceAllocationError> {
		self.require_current_session(session)?;
		let stored = self
			.services
			.platform
			.read_core_storage(records_key(session))
			.await
			.map_err(AllowanceAllocationError::RenewalRecords)?;
		Ok(match stored {
			None => BulletinRecords::default(),
			Some(bytes) => BulletinRecords::decode_all(&mut &bytes[..]).unwrap_or_else(|error| {
				warn!(%error, "discarding undecodable Bulletin renewal records");
				BulletinRecords::default()
			}),
		})
	}

	/// Change the stored records in one read-modify-write cycle.
	async fn update_bulletin_records(
		&self,
		session: &AuthoritySession,
		change: impl FnOnce(&mut BulletinRecords),
	) -> Result<(), AllowanceAllocationError> {
		let _records = self.bulletin_renewals.records_lock.lock().await;
		let mut records = self.read_bulletin_records(session).await?;
		let before = records.clone();
		change(&mut records);
		if records == before {
			return Ok(());
		}
		self.require_current_session(session)?;
		self.services
			.platform
			.write_core_storage(records_key(session), records.encode())
			.await
			.map_err(AllowanceAllocationError::RenewalRecords)
	}
}

/// Where the wallet of `session` stores its Bulletin records.
fn records_key(session: &AuthoritySession) -> CoreStorageKey {
	CoreStorageKey::BulletinRenewals { root_public_key: session.public_key }
}

/// Read the authorization until the `count` claims made after `before` show
/// in its caps.
///
/// With `grant` known, that is once the caps grew by `count` grants. Without
/// it, once they grew at all, which is how the first claim is measured.
async fn wait_for_claims(
	bulletin: &RpcClient,
	account: &[u8; 32],
	before: &api::BulletinState,
	count: u32,
	grant: Option<&api::BulletinAmount>,
) -> Result<api::BulletinState, AllowanceAllocationError> {
	let started = Instant::now();
	loop {
		let state = fetch_bulletin_state(bulletin, account).await?;
		let arrived = match grant {
			Some(grant) => measured_grant(before, &state, count).is_some_and(|measured| {
				measured.bytes >= grant.bytes && measured.transactions >= grant.transactions
			}),
			None => measured_grant(before, &state, 1).is_some(),
		};
		if arrived {
			return Ok(state);
		}
		if started.elapsed() >= CLAIMS_WAIT {
			return Err(StatementAllowanceError::BulletinAuthorizationTimeout.into());
		}
		futures_timer::Delay::new(CLAIMS_POLL_INTERVAL).await;
	}
}

#[cfg(test)]
mod tests;
