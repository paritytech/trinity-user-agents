use futures::{FutureExt, executor::block_on};

use super::*;
use crate::{
	durable::{
		model::{
			DurableTxFailureKind, DurableTxState, DurableTxStatus, OnDependencyFailure,
			TransactionDependency,
		},
		oracle::{DurableRegistry, Unobservable},
		policy::GiveUpReason,
		testing::{
			DeferredTxHarness, FakeChain, ScriptedPolicy, ServesTestDomains, engine_with,
			extrinsic, insert, pending_presigned, test_engine, test_plan, test_submission,
			without_plan,
		},
	},
	test_support::wait_until,
};

/// What a test domain refuses a registration with.
#[derive(Debug, thiserror::Error)]
enum DomainRefusal {
	#[error("an item is already spent")]
	ItemSpent,
	#[error(transparent)]
	Db(#[from] DbError),
}

impl From<rusqlite::Error> for DomainRefusal {
	fn from(error: rusqlite::Error) -> Self {
		Self::Db(error.into())
	}
}

fn domain() -> DomainId {
	DomainId::new("test")
}

fn request<E>(extrinsics: Vec<MortalExtrinsic>) -> DurableRequest<E> {
	DurableRequest::presigned(domain(), Some(GroupId::new("op")), without_plan(extrinsics)).unwrap()
}

#[test]
fn a_request_with_no_extrinsic_cannot_be_built() {
	assert!(matches!(
		DurableRequest::<DbError>::presigned(domain(), None, vec![]),
		Err(EmptyRequest)
	));
}

#[test]
fn registered_ids_come_back_in_order_and_are_owned_by_their_watch() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);

	let ids = block_on(engine.execute(request(vec![extrinsic(1, 100, 64), extrinsic(2, 100, 64)])))
		.unwrap();

	assert!(ids[0] < ids[1]);
	assert_eq!(
		block_on(engine.group(&domain(), &GroupId::new("op"))).unwrap(),
		vec![pending_presigned(ids[0], 1), pending_presigned(ids[1], 2)]
	);
	assert!(ids.iter().all(|id| engine.ownership.is_owned(*id)));
}

/// Each extrinsic is submitted only after the row that tracks it commits.
#[test]
fn committed_extrinsics_are_broadcast() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);

	block_on(engine.execute(request(vec![extrinsic(1, 100, 64)]))).unwrap();

	wait_until(
		|| chain.state().submitted == vec![extrinsic(1, 100, 64).extrinsic],
		"the registered extrinsic is submitted",
	);
}

/// A caller can stop waiting once the write is under way, as a cancelled
/// FFI call does. The rows still commit, so their extrinsics must still
/// be broadcast: nothing else holds the signed bytes.
#[test]
fn a_registration_whose_caller_gives_up_still_broadcasts() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);

	let mut registering = Box::pin(engine.execute(request(vec![extrinsic(1, 100, 64)])));
	assert!(registering.as_mut().now_or_never().is_none());
	drop(registering);

	wait_until(|| chain.state().submitted.len() == 1, "the committed extrinsic is submitted");
}

/// A recovery pass may run the moment the rows commit. Ownership is taken
/// inside the write, so the pass never evaluates a transaction its watch is
/// about to decide.
#[test]
fn a_registered_transaction_is_owned_before_its_rows_commit() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);
	let probe = engine.clone();

	let (_, owned_in_write) =
		block_on(engine.execute_with(request(vec![extrinsic(1, 100, 64)]), move |_, ids| {
			Ok::<_, DbError>(probe.ownership.is_owned(ids[0]))
		}))
		.unwrap();

	assert!(owned_in_write);
}

/// A domain locks the items a transaction spends in the same write as the
/// ledger row, so neither can exist without the other.
#[test]
fn the_hook_writes_its_rows_in_the_same_transaction_with_the_new_ids() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);

	let (ids, hooked) =
		block_on(engine.execute_with(request(vec![extrinsic(1, 100, 64)]), |tx, ids| {
			tx.execute_batch("CREATE TABLE locks (tx_id INTEGER NOT NULL)")?;
			tx.execute("INSERT INTO locks (tx_id) VALUES (?1)", [ids[0].0])?;
			Ok::<_, DbError>(ids.to_vec())
		}))
		.unwrap();

	let locked: i64 = block_on(
		engine
			.db
			.read(|conn| Ok(conn.query_row("SELECT tx_id FROM locks", [], |row| row.get(0))?)),
	)
	.unwrap();
	assert_eq!(hooked, ids.clone());
	assert_eq!(locked, ids[0].0);
}

/// The domain finds an item it meant to lock already spent and refuses the
/// registration: nothing may be recorded, owned or submitted.
#[test]
fn a_failing_hook_rolls_back_every_row_and_broadcasts_nothing() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);

	let result = block_on(engine.execute_with(
		request(vec![extrinsic(1, 100, 64), extrinsic(2, 100, 64)]),
		|tx, _| -> Result<(), DomainRefusal> {
			tx.execute_batch("CREATE TABLE locks (tx_id INTEGER NOT NULL)")?;
			Err(DomainRefusal::ItemSpent)
		},
	));

	let tables: i64 = block_on(engine.db.read(|conn| {
		Ok(conn.query_row(
			"SELECT count(*) FROM sqlite_schema WHERE name = 'locks'",
			[],
			|row| row.get(0),
		)?)
	}))
	.unwrap();
	std::assert_matches!(result, Err(RegistrationError::Hook(DomainRefusal::ItemSpent)));
	assert_eq!(block_on(engine.group(&domain(), &GroupId::new("op"))).unwrap(), vec![]);
	assert_eq!(tables, 0);
	assert_eq!(chain.state().submitted.len(), 0);
	assert!(!engine.ownership.is_owned(DurableTxId(1)));
}

/// A rolled-back id is handed out again, so its ownership must be given
/// up rather than marked released: the same bytes registered again under
/// the reused id are still watched.
#[test]
fn the_same_extrinsic_registered_again_after_a_rollback_is_broadcast() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);
	let refused = block_on(engine.execute_with(request(vec![extrinsic(1, 100, 64)]), |_, _| {
		Err::<(), _>(DbError::Connection("domain refused".into()))
	}));
	assert!(refused.is_err());

	block_on(engine.execute(request(vec![extrinsic(1, 100, 64)]))).unwrap();

	wait_until(|| chain.state().submitted.len() == 1, "the registered extrinsic is submitted");
}

#[test]
fn an_unregistered_domain_cannot_register() {
	let chain = FakeChain::new(130, 140);
	let (_dir, engine, _timer) = test_engine(&chain);
	let orphan = DurableRequest::presigned(
		DomainId::new("orphan"),
		None,
		without_plan(vec![extrinsic(1, 100, 64)]),
	)
	.unwrap();

	std::assert_matches!(
		block_on(engine.execute(orphan)),
		Err(RegistrationError::UnknownDomain(domain)) if domain == DomainId::new("orphan")
	);
}

/// Defers `submissions` in the `op` group of the test domain.
fn deferred_in_op<E>(submissions: Vec<DeferredSubmission>) -> DurableRequest<E> {
	DurableRequest::deferred(domain(), Some(GroupId::new("op")), submissions).unwrap()
}

fn op_group(engine: &DurableTxEngine) -> Vec<DurableTxState> {
	block_on(engine.group(&domain(), &GroupId::new("op"))).unwrap()
}

#[test]
fn an_empty_deferral_is_refused() {
	assert!(matches!(
		DurableRequest::<DbError>::deferred(domain(), None, vec![]),
		Err(EmptyRequest)
	));
}

/// Nothing is signed yet, so there is nothing to broadcast or watch: the
/// row waits for its policy.
#[test]
fn a_deferred_transaction_waits_for_its_policy_and_broadcasts_nothing() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let engine = harness.engine();

	let ids =
		harness.defer(deferred_in_op(vec![test_submission(vec![1]), test_submission(vec![1])]));

	let waiting = |id: &DurableTxId| DurableTxState {
		id: *id,
		status: DurableTxStatus::PendingSubmission,
		tx_hash: None,
		attempts: 0,
		plan: Some(test_plan(vec![1])),
		give_up_reason: GiveUpReason::default(),
	};
	assert_eq!(op_group(engine), ids.iter().map(waiting).collect::<Vec<_>>());
	assert_eq!(harness.broadcast(), vec![]);
	assert!(ids.iter().all(|id| !engine.ownership.is_owned(*id)));
}

/// A product reads how many attempts a transaction took from its group.
#[test]
fn a_group_lists_the_attempts_a_policy_built() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::building_everything());
	let ids = harness.defer(deferred_in_op(vec![test_submission(vec![1])]));
	harness.wait_for(ids[0], DurableTxStatus::Pending);

	let built = DurableTxState {
		id: ids[0],
		status: DurableTxStatus::Pending,
		tx_hash: Some(harness.broadcast()[0].hash()),
		attempts: 1,
		plan: Some(test_plan(vec![1])),
		give_up_reason: GiveUpReason::default(),
	};
	assert_eq!(op_group(harness.engine()), vec![built]);
}

/// A presigned transaction with a plan is rebuilt from it after a failure,
/// so the row must keep it.
#[test]
fn a_presigned_transaction_keeps_the_plan_that_rebuilds_it() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let submission =
		DurableSubmission { extrinsic: extrinsic(1, 100, 64), plan: Some(test_plan(vec![1])) };
	let request = DurableRequest::presigned(domain(), None, vec![submission]).unwrap();

	let id = harness.defer(request)[0];

	let entry = block_on(harness.engine().db.read(move |conn| dao::entry(conn, id)));
	assert_eq!(entry.unwrap().and_then(|entry| entry.plan), Some(test_plan(vec![1])));
	let presigned_sent = || harness.broadcast() == vec![extrinsic(1, 100, 64).extrinsic];
	wait_until(presigned_sent, "the presigned extrinsic is broadcast");
}

/// The domain locks what the deferred transaction will spend in the same
/// write. When that fails, the deferral must roll back with it, or a row
/// would be built that spends nothing locked.
#[test]
fn a_deferral_rolls_back_when_locking_what_it_spends_fails() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let engine = harness.engine();
	let request = deferred_in_op(vec![test_submission(vec![1])]);

	let result =
		block_on(engine.execute_with(request, |_, _| Err::<(), _>(DomainRefusal::ItemSpent)));

	std::assert_matches!(result, Err(RegistrationError::Hook(DomainRefusal::ItemSpent)));
	assert_eq!(op_group(engine), vec![]);
}

fn planned_in_op<E: Send + 'static>(
	plan: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<Vec<DeferredSubmission>, E> + Send + 'static,
) -> DurableRequest<E> {
	let group = Some(GroupId::new("op"));
	DurableRequest::deferred_in(domain(), group, plan)
}

/// A domain that works its params out from rows it reads in the same
/// write gets one waiting row per params, built by its policy.
#[test]
fn a_deferral_planned_in_the_write_records_one_waiting_row_per_params() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let engine = harness.engine();
	let request = planned_in_op(|_| {
		Ok::<_, DbError>(vec![test_submission(vec![7]), test_submission(vec![8])])
	});

	let (ids, ()) = block_on(engine.execute_with(request, |_, _| Ok::<_, DbError>(()))).unwrap();

	let expected: Vec<_> = ids
		.iter()
		.zip([7, 8])
		.map(|(id, params)| DurableTxState {
			id: *id,
			status: DurableTxStatus::PendingSubmission,
			tx_hash: None,
			attempts: 0,
			plan: Some(test_plan(vec![params])),
			give_up_reason: GiveUpReason::default(),
		})
		.collect();
	assert_eq!(op_group(engine), expected);
}

/// The domain finds what it would spend already spent while planning, so
/// nothing may be recorded and the hook never runs.
#[test]
fn a_plan_that_refuses_records_nothing() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let engine = harness.engine();
	let request = planned_in_op(|_| Err(DomainRefusal::ItemSpent));

	let result = block_on(engine.execute_with(request, |_, _| -> Result<(), DomainRefusal> {
		panic!("the hook runs only after the rows are recorded")
	}));

	std::assert_matches!(result, Err(RegistrationError::Hook(DomainRefusal::ItemSpent)));
	assert_eq!(op_group(engine), vec![]);
}

/// One transaction of the `op` group that waits for `dependency`.
fn dependent_request<E>(dependency: TransactionDependency) -> DurableRequest<E> {
	let submission =
		DeferredSubmission { params: PolicyParams(vec![1]), depends_on: vec![dependency] };
	deferred_in_op(vec![submission])
}

/// A dependent of a transaction that does not exist would wait forever, so
/// nothing is recorded.
#[test]
fn a_dependency_on_an_unknown_transaction_refuses_the_registration() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let unknown = DurableTxId(42);

	let result =
		block_on(harness.engine().execute(dependent_request(TransactionDependency::new(unknown))));

	std::assert_matches!(result, Err(RegistrationError::UnknownDependency(id)) if id == unknown);
	assert_eq!(op_group(harness.engine()), vec![]);
}

/// Nothing orders transactions of two chains, so a success on the other
/// chain says nothing about whether the dependent is valid.
#[test]
fn a_dependency_on_another_chain_refuses_the_registration() {
	let chain = FakeChain::new(130, 140);
	let elsewhere = DomainId::new("elsewhere");
	let registry = DurableRegistry::new().serving(domain(), Arc::new(Unobservable)).serving_on(
		elsewhere.clone(),
		H256::repeat_byte(1),
		Arc::new(Unobservable),
	);
	let (_dir, engine, _timer) = engine_with(&chain, registry);
	let foreign = insert(&engine.db, &elsewhere, extrinsic(1, 100, 64));

	let result = block_on(engine.execute(dependent_request(TransactionDependency::new(foreign))));

	std::assert_matches!(
		result, Err(RegistrationError::DependencyOnOtherChain { dependency, .. }) if dependency == foreign
	);
	assert_eq!(op_group(&engine), vec![]);
}

/// A transaction of a domain no one serves is never decided, so its
/// dependent would wait forever.
#[test]
fn a_dependency_in_an_unserved_domain_refuses_the_registration() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::never_answering());
	let unserved = harness.leave_waiting(DomainId::new("removed"), test_plan(vec![]));

	let result = block_on(
		harness
			.engine()
			.execute(dependent_request(TransactionDependency::new(unserved))),
	);

	std::assert_matches!(
		result, Err(RegistrationError::DependencyInUnservedDomain { dependency, .. }) if dependency == unserved
	);
	assert_eq!(op_group(harness.engine()), vec![]);
}

/// A dependency that already failed is handled like one that fails later:
/// a pass cascades it or its policy decides. Refusing it would be a third
/// path the domain has to handle.
#[test]
fn a_dependency_that_already_failed_is_accepted() {
	let harness = DeferredTxHarness::with_policy(ScriptedPolicy::giving_up());
	let failed = harness.defer_one();
	harness.wait_for(failed, DurableTxStatus::Failure(DurableTxFailureKind::Abandoned));
	let dependency = TransactionDependency { id: failed, on_failure: OnDependencyFailure::Cascade };

	let ids = block_on(harness.engine().execute(dependent_request(dependency))).unwrap();

	assert_eq!(harness.status(ids[0]), DurableTxStatus::PendingSubmission);
}
