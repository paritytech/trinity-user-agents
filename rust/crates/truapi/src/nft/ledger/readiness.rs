//! When the ledger serves products. This installation must be the user's
//! active one, and backup recovery must have finished.

use core::pin::pin;

use futures::{
	StreamExt,
	future::{self, Either},
	stream,
};

use super::NftLedger;
use crate::{
	durable::RegistrationError, host_logic::session::SessionState,
	installation::InstallationStatus, nft::StartOperationError,
	session_usernames::SessionUsernames, store::DbError, stream_extensions::StreamExtensions,
};

/// The user signed out, or another one signed in, while a call waited for the
/// purses to be ready.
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

impl NftLedger {
	/// Waits until this installation is the active one and backup recovery has
	/// finished. Fails when no user is signed in, or when the user signs out or
	/// another one signs in during the wait.
	///
	/// Every method that serves a product calls this first. Until recovery
	/// finishes, purses can lack items, names and owners. Once a device
	/// transfer has started, purses must not change.
	pub async fn wait_until_purses_ready(&self) -> Result<(), SessionEnded> {
		let session_ended = pin!(wait_until_session_ends(&self.session_state));
		let ready = pin!(self.wait_until_active_and_recovered());
		match future::select(session_ended, ready).await {
			Either::Left(_) => Err(SessionEnded),
			Either::Right(_) => Ok(()),
		}
	}

	/// Waits until this installation is the active one and backup recovery has
	/// finished, whether or not a user is signed in.
	async fn wait_until_active_and_recovered(&self) {
		let statuses = self.installation.active_installation_status();
		let active = statuses.map(|status| status == InstallationStatus::Active);
		let recovered = self.recovery.observe_finished();
		let ready = active.combine_latest(recovered).map(|(active, recovered)| active && recovered);
		// A stream ends once its value can no longer change. If the purses are
		// not ready then, they never will be, so this must not return.
		ready.chain(stream::pending()).any(future::ready).await;
	}

	/// Does the same as [`Self::wait_until_purses_ready`], with the error of a
	/// call that registers moves.
	pub async fn wait_until_moves_can_start(
		&self,
	) -> Result<(), RegistrationError<StartOperationError>> {
		self.wait_until_purses_ready()
			.await
			.map_err(|ended| RegistrationError::Hook(ended.into()))
	}
}

/// Waits until the current session ends or another one replaces it. Returns
/// immediately when no user is signed in. A changed username is still the same
/// session.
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

#[cfg(test)]
mod tests;
