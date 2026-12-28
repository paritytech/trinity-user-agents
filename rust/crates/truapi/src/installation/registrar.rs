//! [`InstallationIdRegistrar`]: owns the id of this installation and registers it
//! in the `AccountDataStore` contract, so that a reinstall finds the keys derived
//! under it.

use core::{ops::ControlFlow, time::Duration};
use std::sync::Arc;

use futures::{
	StreamExt, future,
	stream::{self, BoxStream},
};

use super::{
	InstallationId, InstallationProvider, InstallationStatus, StoredInstallation,
	load_or_create_installation,
};
use crate::{
	BackgroundTask, Spawner,
	durable::{DurableTxEngine, DurableTxId, RegistrationError},
	host_logic::session::SessionState,
	installation_registry::{
		RegistryCallBuilder, RegistryWrite, StoreWriteError, has_open_or_successful_write,
		observe_registered, store_write,
	},
	pgas_claims::{PgasClaimError, PgasClaimRetryLimit, PgasClaims},
	store::{Db, DbError},
	stream_extensions::StreamExtensions,
	time::{Backoff, Timer, retry_on},
};

/// The pauses between failed tries to store the registration, for example while there is
/// no connection to read the balance of the paying account. They stay short, because no
/// coin transaction is built before the registration.
const RETRY_PAUSES: Backoff = Backoff::new(Duration::from_secs(5), Duration::from_mins(1));

/// Whether the installation id is registered in the contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationState {
	/// It is, for good.
	Registered,
	/// It is not yet, so a reinstall would not find what is derived under it.
	Pending {
		/// When the id was created, in Unix seconds.
		since: u64,
	},
}

/// What registering the id runs on.
pub struct RegistrationDeps {
	/// The address of the contract.
	pub contract: [u8; 20],
	/// The engine that sends the write. It serves
	/// [`with_installation_registry`](crate::installation_registry::with_installation_registry).
	pub engine: Arc<DurableTxEngine>,
	/// Claims PGAS for the account that pays for the write.
	pub claims: PgasClaims,
	/// Says which account pays, and whether it can afford the write.
	pub call_builder: Arc<dyn RegistryCallBuilder>,
	/// Says whether this installation is the active one.
	pub host: Arc<dyn InstallationProvider>,
	/// The signed-in session, whose seed the paying account comes from.
	pub session_state: Arc<SessionState>,
	/// Waits between failed tries.
	pub timer: Arc<dyn Timer>,
	/// Where the background job runs.
	pub spawner: Spawner,
}

/// The id of this installation, and its registration in the contract.
///
/// A background job stores the contract write once per app start, unless one is
/// stored. The submission policy of the write does all retries. Dropping the
/// registrar cancels the job, and a stored write goes on without it.
pub struct InstallationIdRegistrar {
	installation: StoredInstallation,
	/// None when the stack names no contract.
	registration: Option<Registration>,
}

/// A registration that runs.
struct Registration {
	engine: Arc<DurableTxEngine>,
	write: RegistryWrite,
	_job: BackgroundTask,
}

impl InstallationIdRegistrar {
	/// Loads the id from `store`, or stores `fresh` as the id at `now`, in Unix
	/// seconds. This needs no connection. Then registers the id in the
	/// background. Without `registration` the id is registered nowhere.
	pub async fn start(
		store: Db,
		fresh: InstallationId,
		registration: Option<RegistrationDeps>,
		now: u64,
	) -> Result<Self, DbError> {
		let installation =
			store.write(move |tx| load_or_create_installation(tx, fresh, now)).await?;
		let registration =
			registration.map(|deps| Registration::start(store, installation.id(), deps));
		Ok(Self { installation, registration })
	}

	/// The id of this installation.
	pub fn id(&self) -> InstallationId {
		self.installation.id()
	}

	/// Whether the id is registered, now and after every change. It never is when
	/// the stack names no contract.
	pub fn observe_registration(&self) -> BoxStream<'static, RegistrationState> {
		let pending = RegistrationState::Pending { since: self.installation.created_at() };
		let Some(Registration { engine, write, .. }) = &self.registration else {
			return stream::once(future::ready(pending)).boxed();
		};
		let states = observe_registered(engine, write).map(move |read| {
			let is_registered = read.unwrap_or_else(|error| {
				tracing::warn!(%error, "the state of the installation registration is unreadable");
				false
			});
			if is_registered { RegistrationState::Registered } else { pending }
		});
		states.boxed()
	}
}

impl Registration {
	fn start(store: Db, installation: InstallationId, deps: RegistrationDeps) -> Self {
		let write = RegistryWrite { installation, contract: deps.contract };
		let engine = deps.engine.clone();
		let spawner = deps.spawner.clone();
		let job = RegistrationJob { store, write, deps };
		Self { engine, write, _job: spawner.create_task(job.run()) }
	}
}

/// The background job, which ends once the write is stored.
struct RegistrationJob {
	store: Db,
	write: RegistryWrite,
	deps: RegistrationDeps,
}

/// Why a try to store the write failed.
#[derive(Debug, thiserror::Error)]
enum RegistrationAttemptError {
	/// The ledger could not be read.
	#[error(transparent)]
	Ledger(#[from] DbError),
	/// The paying account, or whether it can afford the write, is not known.
	#[error("the funds of the paying account are unknown: {0}")]
	Funds(#[from] anyhow::Error),
	/// The claim was not registered.
	#[error(transparent)]
	Claim(#[from] RegistrationError<PgasClaimError>),
	/// The write was not registered.
	#[error(transparent)]
	Write(#[from] RegistrationError<StoreWriteError>),
}

impl RegistrationJob {
	async fn run(self) {
		if !self.wait_until_active_and_signed_in().await {
			return;
		}
		let mut pauses = RETRY_PAUSES;
		let try_to_store = || async {
			match self.store_write_once().await {
				Ok(()) => ControlFlow::Break(()),
				Err(error) => ControlFlow::Continue(error),
			}
		};
		retry_on(&*self.deps.timer, try_to_store, |error| {
			tracing::warn!(%error, "the installation registration is not stored yet");
			pauses.next_pause()
		})
		.await;
	}

	/// Waits until a user is signed in and this installation is the active one.
	/// Returns false when the host reports no status any more.
	///
	/// A change of the session only says that it has to be looked at again. The session
	/// itself is read at that moment, because the user can have signed out since the change.
	async fn wait_until_active_and_signed_in(&self) -> bool {
		let RegistrationDeps { host, session_state, .. } = &self.deps;
		let statuses = host.active_installation_status();
		let changes = statuses.combine_latest(session_state.subscribe());
		let is_ready = |status: &InstallationStatus| {
			*status == InstallationStatus::Active && session_state.current().is_some()
		};
		let mut ready = changes.filter(|(status, _)| future::ready(is_ready(status)));
		ready.next().await.is_some()
	}

	/// Stores the write, and a claim that pays for it when the account cannot. Does
	/// nothing when the write is stored already.
	async fn store_write_once(&self) -> Result<(), RegistrationAttemptError> {
		let write = self.write;
		if self.store.read(move |conn| has_open_or_successful_write(conn, &write)).await? {
			return Ok(());
		}
		let RegistryWrite { installation, contract } = write;
		let funds = self.deps.call_builder.read_funds(contract, installation).await?;
		let claim = if funds.covers_write { None } else { Some(self.claim_pgas().await?) };
		match store_write(&self.deps.engine, write, claim).await {
			Ok(()) | Err(RegistrationError::Hook(StoreWriteError::AlreadyStored)) => Ok(()),
			Err(error) => Err(error.into()),
		}
	}

	/// The claim that pays for the write. It is tried until it succeeds.
	async fn claim_pgas(&self) -> Result<DurableTxId, RegistrationAttemptError> {
		let payer = self.deps.call_builder.payer()?;
		let claims = &self.deps.claims;
		Ok(claims.claim_or_find_active(payer, PgasClaimRetryLimit::Indefinite).await?)
	}
}

#[cfg(test)]
mod tests;
