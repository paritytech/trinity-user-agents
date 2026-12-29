use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures::executor::block_on;
use subxt::utils::AccountId32;

use super::*;
use crate::{
	durable::set_status,
	host_logic::session::SessionState,
	installation_registry::testing::{
		CONTRACT, FakeRegistryCallBuilder, Funds, PAYER, StoredWrite, registry_engine,
		registry_write, stored_writes,
	},
	nft::TestInstallation,
	store::open_memory_core_db,
	test_support::{next, session_info, wait_until},
	time::ManualTimer,
};
use truapi::latest::GenericError;

mod live;

const ID: InstallationId = InstallationId([9; 32]);

/// When the core first started, in Unix seconds.
const FIRST_START: u64 = 1_000;

/// A store, and what a registrar over it runs on. The payer, the status of the
/// phone and the clock are under the control of the test.
struct Setup {
	db: Db,
	engine: Arc<DurableTxEngine>,
	call_builder: Arc<FakeRegistryCallBuilder>,
	host: Arc<TestInstallation>,
	session_state: Arc<SessionState>,
	timer: Arc<ManualTimer>,
	spawner: Spawner,
	/// How many of the started jobs have ended.
	ended_jobs: Arc<AtomicUsize>,
}

impl Setup {
	fn with_funds(funds: Funds) -> Self {
		let db = open_memory_core_db();
		let call_builder = FakeRegistryCallBuilder::with_funds(funds);
		let host = Arc::new(TestInstallation::active(ID));
		let engine = registry_engine(db.clone(), call_builder.clone(), host.clone());
		let session_state = signed_in_session();
		let (spawner, ended_jobs) = Spawner::counting();
		let timer = Arc::default();
		Self { db, engine, call_builder, host, session_state, timer, spawner, ended_jobs }
	}

	/// Starts the registrar, as each start of the core does.
	fn start(&self) -> InstallationIdRegistrar {
		self.start_on(self.host.clone())
	}

	/// Starts the registrar on a phone whose status `host` reports.
	fn start_on(&self, host: Arc<dyn InstallationProvider>) -> InstallationIdRegistrar {
		self.start_for_contract(CONTRACT, host)
	}

	/// Starts the registrar for `contract`, on a phone whose status `host` reports.
	fn start_for_contract(
		&self,
		contract: [u8; 20],
		host: Arc<dyn InstallationProvider>,
	) -> InstallationIdRegistrar {
		let deps = RegistrationDeps {
			contract,
			engine: self.engine.clone(),
			claims: self.claims(),
			call_builder: self.call_builder.clone(),
			host,
			session_state: self.session_state.clone(),
			timer: self.timer.clone(),
			spawner: self.spawner.clone(),
		};
		let start = InstallationIdRegistrar::start(self.db.clone(), ID, Some(deps), FIRST_START);
		block_on(start).unwrap()
	}

	fn claims(&self) -> PgasClaims {
		PgasClaims::new(self.engine.clone())
	}

	/// The stored writes of the installation.
	fn writes(&self) -> Vec<StoredWrite> {
		stored_writes(&self.db, registry_write(ID))
	}

	fn wait_for_write(&self) {
		wait_until(|| !self.writes().is_empty(), "the write is stored");
	}

	/// Waits until `count` of the started jobs have ended.
	fn wait_for_ended_jobs(&self, count: usize) {
		wait_until(|| self.ended_jobs.load(Ordering::SeqCst) == count, "the jobs end");
	}

	/// Waits until the job sleeps after its first failed try.
	fn wait_for_failed_try(&self) {
		wait_until(|| self.timer.sleeps() == 1, "the job waits after a failed try");
	}

	/// The PGAS claim into `account` that is active now.
	fn active_claim(&self, account: AccountId32) -> Option<DurableTxId> {
		let claims = self.claims();
		let claimed = block_on(claims.claim(account, PgasClaimRetryLimit::Indefinite));
		match claimed {
			Err(RegistrationError::Hook(PgasClaimError::AlreadyClaiming(active))) => Some(active),
			_ => None,
		}
	}
}

/// The state of a user who is signed in.
fn signed_in_session() -> Arc<SessionState> {
	let session_state = SessionState::new();
	session_state.set_session(session_info());
	session_state
}

/// A phone that reports some statuses, and is active after them.
struct ActiveLater<OnRejected> {
	first: Vec<InstallationStatus>,
	/// Called when the job asks for another status, so it has rejected every one of
	/// `first`.
	on_rejected: OnRejected,
}

#[async_trait::async_trait]
impl<OnRejected: Fn() + Clone + Send + Sync + 'static> InstallationProvider
	for ActiveLater<OnRejected>
{
	async fn current_installation(&self) -> Result<InstallationId, GenericError> {
		Ok(ID)
	}

	fn current_status(&self) -> InstallationStatus {
		InstallationStatus::Active
	}

	fn active_installation_status(&self) -> BoxStream<'static, InstallationStatus> {
		let on_rejected = self.on_rejected.clone();
		let active = async move {
			on_rejected();
			InstallationStatus::Active
		};
		stream::iter(self.first.clone()).chain(stream::once(active)).boxed()
	}
}

#[test]
fn an_account_that_can_pay_registers_without_a_claim() {
	let setup = Setup::with_funds(Funds::Enough);
	let _registrar = setup.start();
	setup.wait_for_write();

	assert_eq!(setup.writes()[0].claim, None);
}

/// The balance has to cover the write that is stored then, into the contract that the
/// stack names.
#[test]
fn the_funds_are_read_for_the_write_that_is_stored() {
	let setup = Setup::with_funds(Funds::Enough);
	let _registrar = setup.start();
	setup.wait_for_write();

	let first_question = setup.call_builder.asked_writes()[0];
	assert_eq!(first_question, registry_write(ID));
}

/// The write would be refused for its fee each time it is sent.
#[test]
fn an_account_with_too_little_pgas_claims_first() {
	let setup = Setup::with_funds(Funds::TooLittle);
	let _registrar = setup.start();
	setup.wait_for_write();

	let claim = setup.writes()[0].claim;
	assert!(claim.is_some());
	assert_eq!(claim, setup.active_claim(PAYER));
}

/// The app was closed between the claim and the write of the last start. An
/// account has at most one active claim, so a second one is refused.
#[test]
fn a_registration_depends_on_a_claim_that_is_already_open() {
	let setup = Setup::with_funds(Funds::TooLittle);
	let claims = setup.claims();
	let open = block_on(claims.claim(PAYER, PgasClaimRetryLimit::Indefinite)).unwrap();

	let _registrar = setup.start();
	setup.wait_for_write();

	assert_eq!(setup.writes()[0].claim, Some(open));
}

/// An app that opens without a connection cannot read the balance.
#[test]
fn a_failed_funding_read_is_asked_again() {
	let setup = Setup::with_funds(Funds::Unreadable);
	let _registrar = setup.start();
	setup.wait_for_failed_try();
	assert_eq!(setup.writes(), Vec::new());

	setup.call_builder.set_funds(Funds::Enough);
	setup.timer.advance(Duration::from_secs(5));

	setup.wait_for_write();
}

/// No coin transaction is built before the registration. After an hour without a
/// connection the user must not wait ten more minutes.
#[test]
fn the_pauses_between_tries_grow_to_one_minute() {
	let mut pauses = RETRY_PAUSES;
	let seconds: Vec<u64> = (0..6).map(|_| pauses.next_pause().as_secs()).collect();
	assert_eq!(seconds, [5, 10, 20, 40, 60, 60]);
}

/// A phone that was replaced must not add itself to the list next to the new
/// one.
#[test]
fn a_phone_that_is_not_active_registers_nothing() {
	let setup = Setup::with_funds(Funds::Enough);
	let was_rejected = Arc::new(AtomicBool::new(false));
	let rejected = was_rejected.clone();
	let first = vec![InstallationStatus::Unknown, InstallationStatus::Inactive { active: None }];
	let on_rejected = move || rejected.store(true, Ordering::SeqCst);

	let _registrar = setup.start_on(Arc::new(ActiveLater { first, on_rejected }));
	setup.wait_for_write();

	assert!(was_rejected.load(Ordering::SeqCst), "the write was stored on an inactive phone");
}

#[test]
fn nothing_is_registered_before_a_user_signs_in() {
	let setup = Setup::with_funds(Funds::Enough);
	setup.session_state.clear_session();
	let session_state = setup.session_state.clone();
	let on_rejected = move || session_state.set_session(session_info());
	let first = vec![InstallationStatus::Active];

	let _registrar = setup.start_on(Arc::new(ActiveLater { first, on_rejected }));
	setup.wait_for_write();

	assert!(setup.session_state.current().is_some(), "the write was stored without a user");
}

/// Each write costs a deposit and a fee, so the user would pay twice.
#[test]
fn a_stored_write_is_not_registered_twice() {
	let setup = Setup::with_funds(Funds::Enough);
	let _first_start = setup.start();
	setup.wait_for_ended_jobs(1);
	let _start_while_open = setup.start();
	setup.wait_for_ended_jobs(2);
	assert_eq!(setup.writes().len(), 1);

	set_status(&setup.db, setup.writes()[0].id, "FINALIZED_SUCCESS", None);
	let _start_after_success = setup.start();
	setup.wait_for_ended_jobs(3);
	assert_eq!(setup.writes().len(), 1);
}

/// The policy gives a write up when the account cannot pay. Only the next app
/// start tries again.
#[test]
fn a_write_that_ended_is_registered_again_at_the_next_start() {
	let setup = Setup::with_funds(Funds::Enough);
	let registrar = setup.start();
	setup.wait_for_ended_jobs(1);
	set_status(&setup.db, setup.writes()[0].id, "FAILURE", Some("ABANDONED"));
	assert_eq!(setup.writes().len(), 1);
	drop(registrar);

	let _next_start = setup.start();

	wait_until(|| setup.writes().len() == 2, "the next start stores a new write");
}

/// The stack can name another contract after an update. Its list is empty, and a reinstall
/// reads only that list.
#[test]
fn a_registered_installation_registers_again_in_a_new_contract() {
	let setup = Setup::with_funds(Funds::Enough);
	let _start_with_old_contract = setup.start();
	setup.wait_for_ended_jobs(1);
	set_status(&setup.db, setup.writes()[0].id, "FINALIZED_SUCCESS", None);
	let new_contract = [0x59; 20];

	let registrar = setup.start_for_contract(new_contract, setup.host.clone());
	setup.wait_for_ended_jobs(2);

	let write = RegistryWrite { installation: ID, contract: new_contract };
	assert_eq!(stored_writes(&setup.db, write).len(), 1);
	let state = block_on(registrar.observe_registration().next());
	assert_eq!(state, Some(RegistrationState::Pending { since: FIRST_START }));
}

/// The core stopped, so nothing may go on in its store.
#[test]
fn dropping_the_registrar_cancels_its_job() {
	let setup = Setup::with_funds(Funds::Unreadable);
	let registrar = setup.start();
	setup.wait_for_failed_try();

	drop(registrar);
	setup.call_builder.set_funds(Funds::Enough);
	setup.timer.advance(Duration::from_secs(5));
	setup.wait_for_ended_jobs(1);

	assert_eq!(setup.writes(), Vec::new());
}

/// Keys are derived under the id, so a later start must not use its fresh one.
/// The backup screen shows how long the wallet has been without a registration,
/// which is not the time since the last start.
#[test]
fn a_later_start_keeps_the_id_and_the_time_it_was_created() {
	let setup = Setup::with_funds(Funds::Unreadable);
	assert_eq!(setup.start().id(), ID);
	let later = InstallationIdRegistrar::start(
		setup.db.clone(),
		InstallationId([1; 32]),
		None,
		FIRST_START + 500,
	);
	let registrar = block_on(later).unwrap();

	assert_eq!(registrar.id(), ID);
	let state = next(&mut registrar.observe_registration());
	assert_eq!(state, Some(RegistrationState::Pending { since: FIRST_START }));
}

#[test]
fn the_registration_reads_as_registered_once_the_write_succeeded_for_good() {
	let setup = Setup::with_funds(Funds::Enough);
	let registrar = setup.start();
	setup.wait_for_write();
	let mut states = registrar.observe_registration();
	assert_eq!(next(&mut states), Some(RegistrationState::Pending { since: FIRST_START }));

	set_status(&setup.db, setup.writes()[0].id, "FINALIZED_SUCCESS", None);

	wait_until(
		|| next(&mut states) == Some(RegistrationState::Registered),
		"the state follows the write",
	);
}
