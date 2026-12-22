//! When a ledger serves products: while this installation is the user's
//! active one and backup recovery has finished.

use core::pin::pin;

use futures::{
	StreamExt,
	future::{self, Either},
	stream::{self, BoxStream},
};

use super::NftLedger;
use crate::{
	durable::RegistrationError,
	host_logic::session::SessionState,
	installation::{InstallationProvider, InstallationStatus},
	nft::StartOperationError,
	session_usernames::SessionUsernames,
	store::DbError,
};

/// The user signed out, or another user signed in, while a call waited for
/// the purses to be ready.
#[must_use]
#[derive(Debug, thiserror::Error)]
#[error("the session ended before the purses were ready")]
pub struct SessionEnded;

/// Why the ledger could not be read.
#[must_use]
#[derive(Debug, thiserror::Error)]
pub enum LedgerReadError {
	/// The session ended while the read waited for the purses to be ready.
	#[error(transparent)]
	SessionEnded(#[from] SessionEnded),
	/// The database failed.
	#[error(transparent)]
	Db(#[from] DbError),
}

/// The installation stopped being the active one between the wait of a write
/// and the write itself. Nothing was written.
#[must_use]
#[derive(Debug, thiserror::Error)]
#[error("this installation is {0:?}, expected Active")]
pub struct InstallationNotActive(InstallationStatus);

/// Refuses unless `installation` is the active one. A write runs this in its
/// transaction, so nothing commits after the state for a device transfer was
/// read.
pub fn require_active(
	installation: &dyn InstallationProvider,
) -> Result<(), InstallationNotActive> {
	match installation.current_status() {
		InstallationStatus::Active => Ok(()),
		status => Err(InstallationNotActive(status)),
	}
}

impl NftLedger {
	/// Completes once this installation is the active one and backup recovery
	/// has finished, both at the same time. Without a session, or once the
	/// session ends or another one replaces it, fails instead.
	///
	/// Every method that serves a product starts with it. Before it completes
	/// a purse can miss items, its owner or its name, and after a device
	/// transfer started nothing may change.
	pub async fn wait_until_purses_ready(&self) -> Result<(), SessionEnded> {
		let session_ended = pin!(wait_until_session_ends(&self.session_state));
		let statuses = self.installation.active_installation_status();
		let recovered = self.recovery.observe_finished();
		let ready = pin!(wait_until_active_and_recovered(statuses, recovered));
		match future::select(session_ended, ready).await {
			Either::Left(_) => Err(SessionEnded),
			Either::Right(_) => Ok(()),
		}
	}

	/// [`Self::wait_until_purses_ready`] for a call that registers moves.
	pub async fn wait_until_moves_can_start(
		&self,
	) -> Result<(), RegistrationError<StartOperationError>> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))
	}
}

/// Completes once the session that is active now ended or was replaced by
/// another one, at once when none is active. A username that changes keeps
/// the session.
async fn wait_until_session_ends(session_state: &SessionState) {
	let Some(waiting) = session_state.current() else {
		return;
	};
	let is_other = |_| {
		let current = session_state.current();
		future::ready(!current.is_some_and(|current| current.is_same_session(&waiting)))
	};
	session_state.subscribe().any(is_other).await;
}

/// One change of what the purses wait for.
enum ReadinessChange {
	Active(bool),
	Recovered(bool),
}

/// Completes on the first moment the latest of `statuses` is `Active` and
/// the latest of `recovered` is true.
async fn wait_until_active_and_recovered(
	statuses: BoxStream<'static, InstallationStatus>,
	recovered: BoxStream<'static, bool>,
) {
	let statuses =
		statuses.map(|status| ReadinessChange::Active(status == InstallationStatus::Active));
	let changes = stream::select(statuses, recovered.map(ReadinessChange::Recovered));
	let both = changes.scan((false, false), |(active, recovered), change| {
		match change {
			ReadinessChange::Active(now) => *active = now,
			ReadinessChange::Recovered(now) => *recovered = now,
		}
		future::ready(Some(*active && *recovered))
	});
	if !both.any(future::ready).await {
		// Neither can change any more, so only the session can end the wait.
		future::pending::<()>().await;
	}
}

#[cfg(test)]
mod tests;
