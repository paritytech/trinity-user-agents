use core::{num::NonZeroU32, time::Duration};
use std::sync::Arc;

use futures::{
	FutureExt,
	executor::block_on,
	future::{BoxFuture, join_all},
	stream::BoxStream,
};
use tempfile::TempDir;
use truapi::latest::GenericError;

use super::*;
use crate::{
	durable::DurableTxId,
	host_logic::session::SessionInfo,
	installation::{InstallationId, InstallationProvider},
	nft::{
		HandoffRequest, HandoffTag, ImportRequest, ItemKey, NftLedgerDeps, OperationKey,
		PageRequest, PurseId, PurseTag, ReclaimRequest, ReturnRequest, TransferRequest,
		TransferType,
		testing::{
			TEST_INSTALLATION, TestInstallation, allocate_held_items, finalize_transfer,
			imported_test_key, stored_transfer_params, test_ledger, test_ledger_deps,
			unhinted_item, unmoved_holding,
		},
	},
	store::{Db, open_temporary_core_db},
	test_support::session_info,
};

const PURSE: PurseId = PurseId(0);

/// How long a test watches calls that must not complete.
const IDLE_WATCH: Duration = Duration::from_millis(200);

/// A database on which every ledger call can succeed. Purse 0 has two idle
/// items, one item that was handed off and one finished deposit.
struct UsedPurse {
	_dir: TempDir,
	db: Db,
	idle: Vec<ItemKey>,
}

fn used_purse() -> UsedPurse {
	let (dir, db) = open_temporary_core_db();
	let ledger = test_ledger(db.clone());
	block_on(ledger.create_purse("tickets".to_owned(), PurseTag::default())).unwrap();
	let mut idle = allocate_held_items(&ledger, PURSE, 3);
	let handed_off =
		HandoffRequest { from: PURSE, keys: [idle.remove(2)].into(), tag: handoff_tag() };
	block_on(ledger.hand_off(handed_off, |_| Ok::<_, GenericError>(()), |_, _| Ok(()))).unwrap();
	block_on(ledger.start_imports(import_request(0, operation(1)))).unwrap();
	finalize_transfer(&db, DurableTxId(1));
	let landed = stored_transfer_params(&db)[0].destination;
	block_on(ledger.record_holdings(vec![(landed, Some(unmoved_holding(200)))])).unwrap();
	UsedPurse { _dir: dir, db, idle }
}

fn handoff_tag() -> HandoffTag {
	HandoffTag(b"first cheque".to_vec())
}

fn operation(byte: u8) -> OperationKey {
	OperationKey::new(b"product", [byte; 32])
}

fn import_request(key_index: u32, operation: OperationKey) -> ImportRequest {
	let items = vec![unhinted_item(imported_test_key(key_index))];
	ImportRequest { operation, into: PURSE, items }
}

/// The name of a ledger call, and the call with its error as text.
type NamedCall<'a> = (&'static str, BoxFuture<'a, Result<(), String>>);

fn named<'a, T, E: ToString>(
	name: &'static str,
	call: impl Future<Output = Result<T, E>> + Send + 'a,
) -> NamedCall<'a> {
	let outcome = call.map(|outcome| outcome.map(drop).map_err(|error| error.to_string()));
	(name, outcome.boxed())
}

/// Every ledger call that changes purses, each able to succeed on `purse`.
fn writes<'a>(ledger: &'a NftLedger, purse: &UsedPurse) -> Vec<NamedCall<'a>> {
	let transfer = TransferRequest {
		operation: operation(2),
		from: PURSE,
		transfer: TransferType::Foreign { input: purse.idle[0], into: ItemKey([0xee; 32]) },
	};
	let handoff = HandoffRequest {
		from: PURSE,
		keys: [purse.idle[1]].into(),
		tag: HandoffTag(b"second cheque".to_vec()),
	};
	let reclaim = ReclaimRequest { operation: operation(3), tag: handoff_tag() };
	let refund = ReturnRequest { operation: operation(4), import: operation(1) };
	vec![
		named("create_purse", ledger.create_purse("new".to_owned(), PurseTag::default())),
		named("allocate_items", ledger.allocate_items(PURSE, NonZeroU32::MIN)),
		named("start_transfers", ledger.start_transfers(transfer)),
		named("start_imports", ledger.start_imports(import_request(1, operation(5)))),
		named("start_reclaims", ledger.start_reclaims(reclaim)),
		named("start_returns", ledger.start_returns(refund)),
		named("hand_off", ledger.hand_off(handoff, |_| Ok::<_, GenericError>(()), |_, _| Ok(()))),
	]
}

/// Every ledger call that reads purses for a product.
fn reads<'a>(ledger: &'a NftLedger, purse: &UsedPurse) -> Vec<NamedCall<'a>> {
	let page = PageRequest { index: 0, size: NonZeroU32::MIN };
	let transfer = TransferRequest {
		operation: operation(2),
		from: PURSE,
		transfer: TransferType::Foreign { input: purse.idle[0], into: ItemKey([0xee; 32]) },
	};
	let handoff =
		HandoffRequest { from: PURSE, keys: [purse.idle[1]].into(), tag: HandoffTag(vec![1]) };
	let refund = ReturnRequest { operation: operation(4), import: operation(1) };
	let mut progress = ledger.observe_operation(&operation(1));
	vec![
		named("purses_tagged", ledger.purses_tagged(PurseTag::default())),
		named("purse", ledger.purse(PURSE)),
		named("purse_of", ledger.purse_of(purse.idle[0])),
		named("available_items", ledger.available_items(PURSE, page)),
		named("slots_to_return", ledger.slots_to_return(refund)),
		named("check_transfers_can_start", async move {
			ledger.check_transfers_can_start(&transfer).await
		}),
		named("validate_can_handoff", async move {
			ledger.validate_can_handoff::<GenericError>(&handoff).await
		}),
		named("observe_operation", async move { progress.next().await.expect("a first item") }),
	]
}

/// The names of `calls` that complete within [`IDLE_WATCH`].
async fn completed(calls: Vec<NamedCall<'_>>) -> Vec<&'static str> {
	let watched = calls.into_iter().map(|(name, call)| async move {
		tokio::time::timeout(IDLE_WATCH, call).await.is_ok().then_some(name)
	});
	join_all(watched).await.into_iter().flatten().collect()
}

/// A read that did not wait would return purses without some of their items,
/// names and owners. A write that did not wait would change purses that the new
/// phone already received.
#[tokio::test]
async fn every_product_call_waits_while_another_installation_is_active() {
	let purse = used_purse();
	let installation = Arc::new(TestInstallation::active(TEST_INSTALLATION));
	installation.report(InstallationStatus::Inactive { active: None });
	let ledger =
		NftLedger::new(NftLedgerDeps { installation, ..test_ledger_deps(purse.db.clone()) });

	assert_eq!(completed(reads(&ledger, &purse)).await, Vec::<&str>::new());
	assert_eq!(completed(writes(&ledger, &purse)).await, Vec::<&str>::new());
}

/// An installation whose status stream yields `streamed` and ends, while its
/// current status is `current`.
struct EndedStatusStream {
	streamed: InstallationStatus,
	current: InstallationStatus,
}

#[async_trait::async_trait]
impl InstallationProvider for EndedStatusStream {
	async fn current_installation(&self) -> Result<InstallationId, GenericError> {
		Ok(TEST_INSTALLATION)
	}

	fn current_status(&self) -> InstallationStatus {
		self.current.clone()
	}

	fn active_installation_status(&self) -> BoxStream<'static, InstallationStatus> {
		stream::once(future::ready(self.streamed.clone())).boxed()
	}
}

/// The old phone reads its purses for the transfer once. A later write would be
/// missing on the new phone, which could then spend the items of a cheque.
#[test]
fn a_write_whose_installation_stops_being_active_after_its_wait_is_refused() {
	let purse = used_purse();
	let installation = Arc::new(EndedStatusStream {
		streamed: InstallationStatus::Active,
		current: InstallationStatus::HandingOver,
	});
	let ledger =
		NftLedger::new(NftLedgerDeps { installation, ..test_ledger_deps(purse.db.clone()) });

	for (name, write) in writes(&ledger, &purse) {
		let refusal = block_on(write).expect_err(name);
		let expected = "this installation is HandingOver, expected Active";
		assert!(refusal.ends_with(expected), "{name} was refused with: {refusal}");
	}
}

/// Starts a wait during a handover, changes the session to `session`, ends the
/// handover, and returns the result of the wait.
async fn wait_across_session_change(session: SessionInfo) -> Result<(), SessionEnded> {
	let (_dir, db) = open_temporary_core_db();
	let installation = Arc::new(TestInstallation::active(TEST_INSTALLATION));
	installation.report(InstallationStatus::HandingOver);
	let deps = NftLedgerDeps { installation: installation.clone(), ..test_ledger_deps(db) };
	let session_state = deps.session_state.clone();
	let ledger = NftLedger::new(deps);
	let mut waiting = pin!(ledger.wait_until_purses_ready());
	assert!(waiting.as_mut().now_or_never().is_none());

	session_state.set_session(session);
	installation.report(InstallationStatus::Active);

	waiting.await
}

/// Recovery cannot run after the user signs out, so the call would never return.
/// If another user signs in, the call would continue with that user's purses.
#[tokio::test]
async fn a_wait_ends_with_the_session_it_started_in() {
	let another_user = SessionInfo { public_key: [0x99; 32], ..session_info() };

	std::assert_matches!(wait_across_session_change(another_user).await, Err(SessionEnded));
}

/// The dotNS lookup can find the username at any time. The user is still signed
/// in then, so their calls must not fail.
#[tokio::test]
async fn a_username_found_during_a_wait_does_not_end_it() {
	let renamed = SessionInfo { lite_username: Some("renamed".to_owned()), ..session_info() };

	std::assert_matches!(wait_across_session_change(renamed).await, Ok(()));
}

/// A provider may end its stream once the status can no longer change. That
/// must not make the purses of an inactive installation ready.
#[tokio::test]
async fn an_inactive_status_that_can_no_longer_change_is_never_ready() {
	let (_dir, db) = open_temporary_core_db();
	let inactive = InstallationStatus::Inactive { active: None };
	let installation =
		Arc::new(EndedStatusStream { streamed: inactive.clone(), current: inactive });
	let ledger = NftLedger::new(NftLedgerDeps { installation, ..test_ledger_deps(db) });

	let waited = ledger.wait_until_purses_ready();

	assert!(tokio::time::timeout(IDLE_WATCH, waited).await.is_err());
}
