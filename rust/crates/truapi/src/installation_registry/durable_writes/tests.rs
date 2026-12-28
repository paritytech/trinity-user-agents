use futures::executor::block_on;
use subxt::utils::H256;

use super::{oracle::ContractListOracle, policy::RegistryWritePolicy, *};
use crate::{
	chain::{HashAndNumber, Heads},
	durable::{
		CompletionOracle, DeferredDurableTx, DependencyStatus, DependencyStatusRecord,
		DurableTxEntry, GiveUpReason, HeadKind, Preparation, SubmissionPlan, SubmissionPolicy,
		VerdictFailureKind, WaitCondition, Window, set_status,
	},
	installation::InstallationStatus,
	installation_registry::testing::{
		FakeRegistryCallBuilder, Funds, PAYER, registered_installations,
		registered_installations_by_block, registry_engine, registry_write, stored_writes,
	},
	nft::TestInstallation,
	pgas_claims::{PgasClaimRetryLimit, PgasClaims},
	store::open_memory_core_db,
	test_support::next,
};

const INSTALLATION: InstallationId = InstallationId([0x5a; 32]);

fn plan(write: RegistryWrite) -> SubmissionPlan {
	SubmissionPlan { params: PolicyParams(write.encode()) }
}

/// A sent write whose block no node can show.
fn sent(write: RegistryWrite) -> DurableTxEntry {
	DurableTxEntry {
		id: DurableTxId(1),
		domain: registry_domain(),
		group: Some(write.group()),
		tx_hash: H256::zero(),
		window: Window { birth: 1, period: 64 },
		status: DurableTxStatus::Pending,
		scanned_to: None,
		plan: Some(plan(write)),
	}
}

/// A write that waits to be built, released by `claims`.
fn waiting(attempts: u32, claims: &[DurableTxId]) -> DeferredDurableTx {
	let released = |claim: &DurableTxId| DependencyStatusRecord {
		id: *claim,
		status: DependencyStatus::Success,
	};
	DeferredDurableTx {
		id: DurableTxId(1),
		domain: registry_domain(),
		group: None,
		plan: plan(registry_write(INSTALLATION)),
		attempts,
		dependencies: claims.iter().map(released).collect(),
	}
}

/// A policy over a payer with `funds`, on the installation `host`.
fn policy(db: Db, funds: Funds, host: TestInstallation) -> RegistryWritePolicy {
	RegistryWritePolicy::new(db, FakeRegistryCallBuilder::with_funds(funds), Arc::new(host))
}

fn active() -> TestInstallation {
	TestInstallation::active(INSTALLATION)
}

fn answer(policy: &RegistryWritePolicy, stored: DeferredDurableTx) -> Preparation {
	let id = stored.id;
	block_on(policy.prepare(&[stored])).unwrap().remove(&id).unwrap()
}

/// Whether `write` succeeded for good as of now.
fn is_registered(engine: &DurableTxEngine, write: RegistryWrite) -> bool {
	next(&mut observe_registered(engine, &write)).unwrap().unwrap()
}

fn still_waiting() -> Preparation {
	Preparation::Wait(WaitCondition::AskAgain)
}

/// A wallet that opens after days may find no node with the block of its write.
/// Without the list the registration would stay open, and no coin transaction
/// would ever be built.
#[test]
fn the_list_proves_a_registration_whose_block_is_gone() {
	let (_keys, registered) = registered_installations(&[INSTALLATION]);
	let oracle = ContractListOracle::new(Arc::new(registered));
	let block = HashAndNumber { hash: H256([1; 32]), number: 100 };
	let writes = [
		sent(registry_write(INSTALLATION)),
		sent(registry_write(InstallationId([0xe1; 32]))),
		sent(RegistryWrite { installation: INSTALLATION, contract: [0x59; 20] }),
	];

	let pass = block_on(oracle.open_pass(&writes, &Heads { finalized: block, best: block }));

	let pass = pass.ok().unwrap();
	let [listed, not_listed, in_another_contract] = &writes;
	assert!(pass.proven_completed(listed, HeadKind::Finalized));
	assert!(!pass.proven_completed(not_listed, HeadKind::Finalized));
	assert!(!pass.proven_completed(in_another_contract, HeadKind::Finalized));
	assert!(!pass.proven_not_completed(not_listed, HeadKind::Finalized));
}

/// A reorganisation can still drop a write that only the best block shows. If it counted
/// as final, coins would be placed under an installation that a reinstall does not find.
#[test]
fn a_registration_that_only_the_best_block_lists_is_not_final() {
	let head = |byte, number| HashAndNumber { hash: H256([byte; 32]), number };
	let heads = Heads { finalized: head(1, 100), best: head(2, 105) };
	let best = heads.best.hash;
	let (_keys, registered) =
		registered_installations_by_block(
			move |at| {
				if at == best { vec![INSTALLATION] } else { Vec::new() }
			},
		);
	let oracle = ContractListOracle::new(Arc::new(registered));
	let write = sent(registry_write(INSTALLATION));

	let pass = block_on(oracle.open_pass(core::slice::from_ref(&write), &heads)).ok().unwrap();

	assert!(pass.proven_completed(&write, HeadKind::Best));
	assert!(!pass.proven_completed(&write, HeadKind::Finalized));
}

/// The contract cannot tell that a record is of the wrong installation, and the wallet
/// would count as registered.
#[test]
fn a_write_is_built_for_the_installation_and_the_contract_it_names() {
	let call_builder = FakeRegistryCallBuilder::with_funds(Funds::Enough);
	let policy =
		RegistryWritePolicy::new(open_memory_core_db(), call_builder.clone(), Arc::new(active()));
	let write = RegistryWrite { installation: InstallationId([7; 32]), contract: [0x59; 20] };

	let built = answer(&policy, DeferredDurableTx { plan: plan(write), ..waiting(0, &[]) });

	assert!(matches!(built, Preparation::Ready { .. }), "{built:?}");
	assert_eq!(call_builder.asked_writes(), [write, write]);
}

/// Every coin transaction waits for the registration, so a write that failed
/// once must not stay failed until the app starts again.
#[test]
fn a_write_with_a_failed_dispatch_is_built_again_by_its_policy() {
	let policy = policy(open_memory_core_db(), Funds::Enough, active());
	let (write, params) =
		(sent(registry_write(INSTALLATION)), plan(registry_write(INSTALLATION)).params);
	let is_retried = |failure| policy.can_retry(&write, &params, failure);

	assert!(is_retried(VerdictFailureKind::DispatchFailed));
	assert!(is_retried(VerdictFailureKind::Rejected));
	assert!(is_retried(VerdictFailureKind::Expired));
	let rebuilt = answer(&policy, waiting(50, &[]));
	assert!(matches!(rebuilt, Preparation::Ready { .. }), "no number of attempts ends the write");
}

/// The claim of PGAS releases the write as soon as a best block holds it. When a
/// reorganisation drops that block, the account is empty again, and the claim
/// is sent again. A write that gave up then would leave the wallet unregistered
/// until the next app start.
#[test]
fn an_unpaid_write_ends_only_once_its_claim_is_final() {
	let db = open_memory_core_db();
	let call_builder = FakeRegistryCallBuilder::with_funds(Funds::TooLittle);
	let engine = registry_engine(db.clone(), call_builder, Arc::new(active()));
	let claims = PgasClaims::new(engine);
	let claim = block_on(claims.claim(PAYER, PgasClaimRetryLimit::Indefinite)).unwrap();
	let policy = policy(db.clone(), Funds::TooLittle, active());

	set_status(&db, claim, "PENDING_SUCCESS", None);
	let in_a_best_block = answer(&policy, waiting(0, &[claim]));
	set_status(&db, claim, "FINALIZED_SUCCESS", None);
	let finalized = answer(&policy, waiting(0, &[claim]));

	assert_eq!(in_a_best_block, still_waiting());
	assert_eq!(finalized, Preparation::GiveUp(GiveUpReason::default()));
}

/// The app closed after the claim was final, and opens on a node that still syncs.
/// The balance from before the claim must not end the write, because nothing is
/// built without it until the next app start.
#[test]
fn an_unpaid_write_waits_until_the_node_shows_the_block_of_its_claim() {
	let db = open_memory_core_db();
	let call_builder = FakeRegistryCallBuilder::with_funds(Funds::TooLittle);
	let engine = registry_engine(db.clone(), call_builder.clone(), Arc::new(active()));
	let claims = PgasClaims::new(engine);
	let claim = block_on(claims.claim(PAYER, PgasClaimRetryLimit::Indefinite)).unwrap();
	set_status(&db, claim, "FINALIZED_SUCCESS", None);
	let policy = RegistryWritePolicy::new(db, call_builder.clone(), Arc::new(active()));

	let block_of_claim = 1;
	call_builder.set_block(block_of_claim - 1);
	assert_eq!(answer(&policy, waiting(0, &[claim])), still_waiting());
	call_builder.set_block(block_of_claim);
	let given_up = Preparation::GiveUp(GiveUpReason::default());
	assert_eq!(answer(&policy, waiting(0, &[claim])), given_up);
}

/// A reorganisation can still drop a write that only a best block holds. Coins
/// that were built on it could not be found after a reinstall.
#[test]
fn a_write_in_a_best_block_is_not_a_registration_yet() {
	let db = open_memory_core_db();
	let call_builder = FakeRegistryCallBuilder::with_funds(Funds::Unreadable);
	let engine = registry_engine(db.clone(), call_builder, Arc::new(active()));
	let write = registry_write(INSTALLATION);
	block_on(store_write(&engine, write, None)).unwrap();
	let registered_with_status = |status| {
		set_status(&db, stored_writes(&db, write)[0].id, status, None);
		is_registered(&engine, write)
	};

	assert!(!registered_with_status("PENDING_SUCCESS"));
	assert!(registered_with_status("FINALIZED_SUCCESS"));
}

/// A phone that was replaced while its write waited must not add itself to the
/// list again.
#[test]
fn a_write_waits_while_another_installation_is_the_active_one() {
	let host = active();
	host.report(InstallationStatus::Inactive { active: None });
	let policy = policy(open_memory_core_db(), Funds::Enough, host);

	assert_eq!(answer(&policy, waiting(0, &[])), still_waiting());
}

/// The new contract does not know the installations of the old one, so without a
/// second registration a reinstall would not find the coins.
#[test]
fn a_new_contract_address_registers_again() {
	let db = open_memory_core_db();
	let call_builder = FakeRegistryCallBuilder::with_funds(Funds::Unreadable);
	let engine = registry_engine(db.clone(), call_builder, Arc::new(active()));
	let old = registry_write(INSTALLATION);
	let new = RegistryWrite { contract: [0x59; 20], ..old };
	block_on(store_write(&engine, old, None)).unwrap();
	set_status(&db, stored_writes(&db, old)[0].id, "FINALIZED_SUCCESS", None);

	assert!(is_registered(&engine, old));
	assert!(!is_registered(&engine, new));
	block_on(store_write(&engine, new, None)).unwrap();
	assert_eq!(stored_writes(&db, new).len(), 1);
}
