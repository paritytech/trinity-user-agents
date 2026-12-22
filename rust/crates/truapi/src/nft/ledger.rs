//! The ledger, Layer 1's entry point over purses and their items.

mod readiness;
mod transferred_state;

use core::num::NonZeroU32;
use std::sync::Arc;

use futures::{
	StreamExt, TryFutureExt, TryStreamExt,
	stream::{self, BoxStream},
};

pub use self::{
	readiness::{InstallationNotActive, LedgerReadError, SessionEnded},
	transferred_state::{
		ApplyTransferError, ReadTransferError, TransferredHandoff, TransferredIndex,
		TransferredLedger,
	},
};
use self::readiness::require_active;
use super::{
	dao,
	handoff::{HandedOffItem, HandoffError, HandoffRequest, record_handoff, validate_handoff},
	holding::{TrackedHolding, holding_change_tag, record_holdings},
	import::{
		ImportPlan, ImportRequest, StartImportError, plan_imports, validate_imports_can_start,
	},
	imported_secrets::ImportedSecretStore,
	item::{AllocateItemsError, Allocation, ItemPage, PageRequest, allocate_items_in},
	keys::{ItemKey, ItemKeyDeriver, ItemSecrets, ItemSlot},
	operation::{
		DestinationKeys, OperationKey, StartOperationError, TransferProgress, TransferRequest,
		latest_per_source, nft_domain, plan_transfers, progress_of, record_inputs,
		validated_transfer_sources,
	},
	paid_moves::{MovePayments, PaidMoveError, fund_paid_transfers_senders, transfer_modes},
	purse::{CreatePurseError, PurseId, PurseRecord, PurseTag},
	reclaim::{ReclaimRequest, plan_reclaims, record_reclaim_inputs},
	recovery::NftRecovery,
	returns::{
		ReturnRequest, StartedReturn, plan_returns, read_return_items, validated_return_items,
	},
	revoke_hint::RevokeDetectionHint,
	scarcity::{DestinationKind, MoveBudget, MoveBudgetSource},
	standing::IdleItem,
};
use crate::{
	durable::{
		DeferredSubmission, DurableRequest, DurableTxEngine, GroupId, PolicyParams,
		RegistrationError,
	},
	host_logic::session::SessionState,
	installation::{InstallationId, InstallationProvider},
	pgas_claims::PgasClaims,
	store::{Db, DbError},
};

/// What the ledger runs on.
pub struct NftLedgerDeps {
	/// The core database.
	pub db: Db,
	/// The installation items are allocated under, which serves products only
	/// while it is the active one.
	pub installation: Arc<dyn InstallationProvider>,
	/// Derives the keys of new items.
	pub keys: Arc<dyn ItemKeyDeriver>,
	/// Registers and follows the transfers of items.
	pub durable: Arc<DurableTxEngine>,
	/// Exports the secrets of items handed off.
	pub secrets: Arc<dyn ItemSecrets>,
	/// Keeps the secrets of imported keys.
	pub imported: ImportedSecretStore,
	/// Backup recovery, which every product call waits for.
	pub recovery: Arc<NftRecovery>,
	/// The session product calls run in, which ends their wait.
	pub session_state: Arc<SessionState>,
	/// The fee-less move budget, which decides whether a move is paid.
	pub budget: Arc<dyn MoveBudgetSource>,
	/// Registers the PGAS claims paid moves wait for.
	pub claims: PgasClaims,
}

/// Layer 1's store of purses and their items.
#[derive(Clone)]
pub struct NftLedger {
	db: Db,
	installation: Arc<dyn InstallationProvider>,
	keys: Arc<dyn ItemKeyDeriver>,
	durable: Arc<DurableTxEngine>,
	secrets: Arc<dyn ItemSecrets>,
	imported: ImportedSecretStore,
	recovery: Arc<NftRecovery>,
	session_state: Arc<SessionState>,
	budget: Arc<dyn MoveBudgetSource>,
	claims: PgasClaims,
}

impl NftLedger {
	/// A ledger over `deps`.
	pub fn new(deps: NftLedgerDeps) -> Self {
		let NftLedgerDeps {
			db,
			installation,
			keys,
			durable,
			secrets,
			imported,
			recovery,
			session_state,
			budget,
			claims,
		} = deps;
		Self {
			db,
			installation,
			keys,
			durable,
			secrets,
			imported,
			recovery,
			session_state,
			budget,
			claims,
		}
	}

	/// Records a purse under the next free id, one past the largest below
	/// [`PurseId::MAIN`], in one write. Recovery has finished by then, so it can
	/// no longer recreate a purse at that id.
	pub async fn create_purse(
		&self,
		name: String,
		tag: PurseTag,
	) -> Result<PurseId, CreatePurseError> {
		self.wait_until_purses_ready().await?;
		let installation = self.installation.clone();
		self.db
			.write_interactive(move |tx| {
				require_active(installation.as_ref())?;
				dao::insert_purse(tx, &name, &tag)?.ok_or(CreatePurseError::IdsExhausted)
			})
			.await
	}

	/// Every purse carrying `tag`, by id.
	pub async fn purses_tagged(&self, tag: PurseTag) -> Result<Vec<PurseRecord>, LedgerReadError> {
		self.wait_until_purses_ready().await?;
		Ok(self.db.read(move |conn| dao::purses_tagged(conn, &tag)).await?)
	}

	/// The purse with `id`, if any.
	pub async fn purse(&self, id: PurseId) -> Result<Option<PurseRecord>, LedgerReadError> {
		self.wait_until_purses_ready().await?;
		Ok(self.db.read(move |conn| dao::purse(conn, id)).await?)
	}

	/// Derives and records `count` keys at the next indices of `purse` under
	/// the current installation, in one write, so concurrent calls never
	/// share an index. The installation is asked before the write starts.
	pub async fn allocate_items(
		&self,
		purse: PurseId,
		count: NonZeroU32,
	) -> Result<Vec<ItemKey>, AllocateItemsError> {
		self.wait_until_purses_ready().await?;
		let installation = self
			.installation
			.current_installation()
			.await
			.map_err(AllocateItemsError::InstallationUnavailable)?;
		let allocation = Allocation { purse, installation, count };
		let keys = self.keys.clone();
		let provider = self.installation.clone();
		self.db
			.write_interactive(move |tx| {
				require_active(provider.as_ref())?;
				allocate_items_in(tx, allocation, keys.as_ref())?
			})
			.await
	}

	/// One page of `purse`'s Available items, ordered by slot. An item is
	/// Available when its key holds an NFT at the best block; no operation
	/// can hold one yet.
	pub async fn available_items(
		&self,
		purse: PurseId,
		page: PageRequest,
	) -> Result<ItemPage, LedgerReadError> {
		self.wait_until_purses_ready().await?;
		let size = u64::from(page.size.get());
		let offset = u64::from(page.index) * size;
		let read_page =
			move |conn: &rusqlite::Connection| dao::available_items(conn, purse, size + 1, offset);
		let overread = self.db.read(read_page).await?;
		let page_size = page.size.get() as usize;
		Ok(ItemPage::from_overread(overread, page_size))
	}

	/// Every item key, now and after each allocation. Does not wait for the
	/// purses to be ready, because the tracker watches keys while they are not.
	pub fn observe_item_keys(&self) -> BoxStream<'static, Result<Vec<ItemKey>, DbError>> {
		dao::observe_item_keys(&self.db)
	}

	/// Registers the transfers of `request` as one operation, in one write that
	/// checks every item is idle in its purse, allocates destination keys
	/// and records what each transfer spends. Returns once they are registered.
	pub async fn start_transfers(
		&self,
		request: TransferRequest,
	) -> Result<(), RegistrationError<StartOperationError>> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))?;
		let items = request.transfer.inputs();
		if items.is_empty() {
			return Err(RegistrationError::Hook(StartOperationError::NoItems));
		}
		let payments = self
			.prepare_transfer_fee_payment(&request)
			.await
			.map_err(RegistrationError::Hook)?;
		let installation = self.current_installation().await?;
		let planned = self.planned_transfers(request, installation, payments);
		self.durable
			.execute_with(planned, move |tx, ids| record_inputs(tx, items, ids))
			.await
			.map(|_| ())
	}

	/// Refuses `request` as [`Self::start_transfers`] would when its operation
	/// is already registered or one of its items is not idle, without writing.
	/// Registration checks both again in its own write.
	pub async fn check_transfers_can_start(
		&self,
		request: &TransferRequest,
	) -> Result<(), StartOperationError> {
		self.wait_until_purses_ready().await?;
		let request = request.clone();
		self.db
			.read(move |conn| Ok(validated_transfer_sources(conn, &request).map(|_| ())))
			.await?
	}

	/// The installation new keys are allocated under now.
	async fn current_installation(
		&self,
	) -> Result<InstallationId, RegistrationError<StartOperationError>> {
		self.installation.current_installation().await.map_err(|error| {
			RegistrationError::Hook(AllocateItemsError::InstallationUnavailable(error).into())
		})
	}

	/// `request` as a durable request whose transfers are planned in its
	/// write, each paid as `payments` says.
	fn planned_transfers(
		&self,
		request: TransferRequest,
		installation: InstallationId,
		payments: MovePayments,
	) -> DurableRequest<StartOperationError> {
		let group = request.operation.group().clone();
		self.planned_in_write(group, installation, move |tx, keys| {
			plan_transfers(tx, &request, keys, &payments)
		})
	}

	/// How each item of `request` pays for its move, with the PGAS claims of
	/// the paid ones registered. Refuses, before registering any claim, a
	/// request that [`Self::check_transfers_can_start`] refuses.
	async fn prepare_transfer_fee_payment(
		&self,
		request: &TransferRequest,
	) -> Result<MovePayments, StartOperationError> {
		let read_request = request.clone();
		let items = self
			.db
			.read(move |conn| Ok(validated_transfer_sources(conn, &read_request)))
			.await??;
		let sources = items.iter().map(|item| (item.key, item.moves)).collect();
		self.prepare_fee_payment(sources, DestinationKind::Holder).await
	}

	/// How each item a return of `request` moves pays for its move back to
	/// its cheque key, with the PGAS claims of the paid ones registered.
	/// Refuses, before registering any claim, a return that may not start.
	async fn prepare_return_fee_payment(
		&self,
		request: &ReturnRequest,
	) -> Result<MovePayments, StartOperationError> {
		let read_request = request.clone();
		let items = self
			.db
			.read(move |conn| Ok(validated_return_items(conn, &read_request)))
			.await??;
		let sources = items.available.iter().map(|item| (item.key, item.moves)).collect();
		self.prepare_fee_payment(sources, DestinationKind::ChequeKey).await
	}

	/// How each of `sources` pays for its move to a `destination`, with the
	/// PGAS claims of the paid ones registered, each in its own write.
	async fn prepare_fee_payment(
		&self,
		sources: Vec<(ItemKey, Option<u16>)>,
		destination: DestinationKind,
	) -> Result<MovePayments, StartOperationError> {
		let budget = self.budget.current_budget().await.map_err(PaidMoveError::Budget)?;
		let modes = transfer_modes(&budget, &sources, destination)?;
		Ok(fund_paid_transfers_senders(&self.claims, modes).await?)
	}

	/// A durable request of the operation `group` whose transfers `plan` works
	/// out in the registration write, allocating destination keys under
	/// `installation`.
	fn planned_in_write<Plan>(
		&self,
		group: GroupId,
		installation: InstallationId,
		plan: Plan,
	) -> DurableRequest<StartOperationError>
	where
		Plan: FnOnce(
				&rusqlite::Transaction<'_>,
				DestinationKeys<'_>,
			) -> Result<Vec<DeferredSubmission>, StartOperationError>
			+ Send
			+ 'static,
	{
		let deriver = self.keys.clone();
		let provider = self.installation.clone();
		DurableRequest::deferred_in(nft_domain(), Some(group), move |tx| {
			require_active(provider.as_ref())?;
			plan(tx, DestinationKeys { installation, deriver: deriver.as_ref() })
		})
	}

	/// Checks that `request` can start, stores the secret of every key of it,
	/// then registers one move per key into a fresh key of `request.into` and
	/// records that each move spends its key, in one write that checks again.
	/// Each move waits for its key to hold an NFT for up to an hour from now.
	/// Returns once the moves are registered.
	pub async fn start_imports(&self, request: ImportRequest) -> Result<(), StartImportError> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))?;
		let plan = request.plan();
		self.check_imports_can_start(&plan).await.map_err(RegistrationError::Hook)?;
		self.imported
			.store_secrets(request.keys())
			.await
			.map_err(StartImportError::StoreSecrets)?;
		let installation = self.current_installation().await?;
		let sources = plan.sources.clone();
		let planned = self.planned_imports(plan, installation);
		let record = move |tx: &rusqlite::Transaction<'_>, ids: &[_]| {
			record_inputs(tx, sources.keys().copied(), ids)
		};
		self.durable.execute_with(planned, record).await?;
		Ok(())
	}

	/// Registers, under `request.operation`, one move for each key handed off
	/// under `request.tag` that has no move yet or whose latest move failed,
	/// each into a fresh key of the purse it was handed off from. Registers
	/// nothing when every key is moving or moved, and records that each move
	/// spends its key. Each move waits for its key to hold an NFT for up to 30
	/// minutes from now.
	pub async fn start_reclaims(
		&self,
		request: ReclaimRequest,
	) -> Result<(), RegistrationError<StartOperationError>> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))?;
		let installation = self.current_installation().await?;
		let operation = request.operation.clone();
		let group = operation.group().clone();
		let planned = self.planned_in_write(group, installation, move |tx, keys| {
			plan_reclaims(tx, &request, keys).map(independent_submissions)
		});
		let record = move |tx: &rusqlite::Transaction<'_>, ids: &[_]| {
			record_reclaim_inputs(tx, &operation, ids)
		};
		self.durable.execute_with(planned, record).await.map(|_| ())
	}

	/// Once every move of `request.import` is final, registers under
	/// `request.operation` one move for each item it landed that nothing
	/// consumed, back to the key the item came from, and records that each
	/// move spends its item. Answers which items it started and which stay.
	/// Each move waits for its key to hold an NFT for up to 30 minutes.
	pub async fn start_returns(
		&self,
		request: ReturnRequest,
	) -> Result<StartedReturn, RegistrationError<StartOperationError>> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))?;
		let payments = self
			.prepare_return_fee_payment(&request)
			.await
			.map_err(RegistrationError::Hook)?;
		let group = request.operation.group().clone();
		let import = request.import.clone();
		let provider = self.installation.clone();
		let planned = DurableRequest::deferred_in(nft_domain(), Some(group), move |tx| {
			require_active(provider.as_ref())?;
			plan_returns(tx, &request, &payments)
		});
		self.durable
			.execute_with(planned, move |tx, ids| {
				// The moves' inputs are not recorded yet, so this reads the items the plan moved.
				let started = read_return_items(tx, &import)?.into_started();
				record_inputs(tx, started.started.iter().copied(), ids)?;
				Ok(started)
			})
			.await
			.map(|(_, started)| started)
	}

	/// The slots of the items [`Self::start_returns`] would move for
	/// `request` now, read outside any registration, or the refusal it would
	/// answer. The registration checks again.
	pub async fn slots_to_return(
		&self,
		request: ReturnRequest,
	) -> Result<Vec<ItemSlot>, StartOperationError> {
		self.wait_until_purses_ready().await?;
		let items = self.db.read(move |conn| Ok(validated_return_items(conn, &request))).await??;
		Ok(items.available.into_iter().map(|item| item.slot).collect())
	}

	/// Refuses `plan` as [`Self::start_imports`] would before storing any
	/// secret, without writing.
	async fn check_imports_can_start(&self, plan: &ImportPlan) -> Result<(), StartOperationError> {
		let plan = plan.clone();
		self.db.read(move |conn| Ok(validate_imports_can_start(conn, &plan))).await?
	}

	/// `plan` as a durable request whose moves are planned in its write.
	fn planned_imports(
		&self,
		plan: ImportPlan,
		installation: InstallationId,
	) -> DurableRequest<StartOperationError> {
		let group = plan.operation.group().clone();
		self.planned_in_write(group, installation, move |tx, keys| {
			plan_imports(tx, &plan, keys).map(independent_submissions)
		})
	}

	/// The latest transfer of each key `operation` moves, in registration
	/// order, once the purses are ready and after every change. Empty while no
	/// such operation exists.
	pub fn observe_operation(
		&self,
		operation: &OperationKey,
	) -> BoxStream<'static, Result<Vec<TransferProgress>, LedgerReadError>> {
		let progress = self
			.durable
			.observe_group(&nft_domain(), operation.group())
			.map(|transfers| Ok(transfers.and_then(progress_of).map(latest_per_source)?));
		let ledger = self.clone();
		let progress_once_ready =
			async move { ledger.wait_until_purses_ready().await.map(|()| progress) };
		stream::once(progress_once_ready.map_err(LedgerReadError::from)).try_flatten().boxed()
	}

	/// Hands the keys of `request` off: exports their secrets, lets `seal` turn
	/// them into the caller's result, then records the keys as handed off under
	/// the tag and lets `record` store the result, in one write that checks the
	/// keys again. The keys are spent from then on. Returns what `seal`
	/// returned; on any refusal or failure of `record` nothing is written.
	pub async fn hand_off<T, E, Seal, Record>(
		&self,
		request: HandoffRequest,
		seal: Seal,
		record: Record,
	) -> Result<T, HandoffError<E>>
	where
		Seal: FnOnce(&[HandedOffItem]) -> Result<T, E>,
		Record: FnOnce(&rusqlite::Transaction<'_>, &T) -> Result<(), DbError> + Send + 'static,
		T: Send + 'static,
		E: Send + 'static,
	{
		self.wait_until_purses_ready().await?;
		if request.keys.is_empty() {
			return Err(HandoffError::NoItems);
		}
		let budget = self.budget.current_budget().await.map_err(HandoffError::Budget)?;
		let items = self.validate_handoff_under_budget(&request, budget).await?;
		let secrets = self.handed_off_secrets(&items)?;
		let sealed = seal(&secrets).map_err(HandoffError::Seal)?;
		drop(secrets);
		let installation = self.installation.clone();
		self.db
			.write_interactive(move |tx| {
				require_active(installation.as_ref())?;
				record_handoff(tx, &request, &budget, &items)?;
				record(tx, &sealed)?;
				Ok(sealed)
			})
			.await
	}

	/// Checks, in a read, that `request` can be handed off, with every NFT
	/// keeping a fee-less move for the recipient. The write that records it
	/// checks again.
	pub async fn validate_can_handoff<E: Send + 'static>(
		&self,
		request: &HandoffRequest,
	) -> Result<(), HandoffError<E>> {
		self.wait_until_purses_ready().await?;
		let budget = self.budget.current_budget().await.map_err(HandoffError::Budget)?;
		self.validate_handoff_under_budget(request, budget).await?;
		Ok(())
	}

	/// The secret of each of `items`, in order, with the hint its recipient
	/// needs to detect a revoke.
	fn handed_off_secrets<E>(
		&self,
		items: &[IdleItem],
	) -> Result<Vec<HandedOffItem>, HandoffError<E>> {
		let slots: Vec<ItemSlot> = items.iter().map(|item| item.slot).collect();
		let secrets = self.secrets.derive_item_secrets(&slots).map_err(HandoffError::Secrets)?;
		let hints = items.iter().map(|item| item.revision.map(RevokeDetectionHint::from));
		let handed_off = secrets.into_iter().zip(hints);
		Ok(handed_off
			.map(|(secret, revoke_hint)| HandedOffItem { secret, revoke_hint })
			.collect())
	}

	/// Checks, in a read, that `request` can be handed off under `budget`, and
	/// returns each of its keys as it stands.
	async fn validate_handoff_under_budget<E: Send + 'static>(
		&self,
		request: &HandoffRequest,
		budget: MoveBudget,
	) -> Result<Vec<IdleItem>, HandoffError<E>> {
		let read_request = request.clone();
		self.db
			.read(move |conn| Ok(validate_handoff(conn, &read_request, &budget)))
			.await?
	}

	/// The purse `item` belongs to, if it is one of ours.
	pub async fn purse_of(&self, item: ItemKey) -> Result<Option<PurseId>, LedgerReadError> {
		self.wait_until_purses_ready().await?;
		Ok(self.db.read(move |conn| dao::purse_of(conn, &item)).await?)
	}

	/// Stores what each key holds, in one write, then wakes the transfers
	/// waiting for what one of those keys holds to change. The tracker
	/// calls it. Does not wait for the purses to be ready, because moves in
	/// flight have to settle while they are not.
	pub async fn record_holdings(
		&self,
		holdings: Vec<(ItemKey, Option<TrackedHolding>)>,
	) -> Result<(), DbError> {
		let keys: Vec<ItemKey> = holdings.iter().map(|(key, _)| *key).collect();
		self.db.write(move |tx| record_holdings(tx, &holdings)).await?;
		for key in &keys {
			self.durable.on_wait_tag(&nft_domain(), &holding_change_tag(key));
		}
		Ok(())
	}
}

/// Each move `params` describes, waiting for nothing.
fn independent_submissions(params: Vec<PolicyParams>) -> Vec<DeferredSubmission> {
	params.into_iter().map(DeferredSubmission::independent).collect()
}

#[cfg(test)]
mod tests;
