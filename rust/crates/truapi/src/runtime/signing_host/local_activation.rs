use core::time::Duration;
use std::sync::Arc;

use futures::StreamExt;

use super::SigningHost;
use crate::{
	chain::WatchedStorage,
	host_logic::{
		dotns_gateway::DotnsIdentity,
		root_entropy::RootEntropy,
		session::{SessionInfo, SessionState},
	},
	runtime::{
		AccountHolder, RuntimeServices,
		authority::AuthorityError,
		connected_session_ui_info, device_enc_public_key,
		identity::{lookup_session_identity, watch_gateway_registrations},
	},
	session_usernames::SessionUsernames,
};

/// How long a lookup that failed after a gateway registration waits before
/// it reads dotNS again.
pub const LOOKUP_RETRY_DELAY: Duration = Duration::from_secs(5);

/// Activate the wallet from entropy supplied by the embedding host.
#[async_trait::async_trait]
pub trait LocalActivation: Send + Sync {
	/// Activate a local session from the root entropy, deriving the root
	/// public key and marking the session connected.
	async fn activate_local_session(&self, entropy: RootEntropy) -> Result<(), AuthorityError>;

	/// Activate a local session under the host's known `lite_username` until
	/// the dotNS record on Asset Hub answers. A record with a name replaces it.
	async fn activate_local_session_with_identity(
		&self,
		entropy: RootEntropy,
		lite_username: Option<String>,
	) -> Result<(), AuthorityError>;
}

#[async_trait::async_trait]
impl LocalActivation for SigningHost {
	async fn activate_local_session(&self, entropy: RootEntropy) -> Result<(), AuthorityError> {
		self.activate_local_session_with_identity(entropy, None).await
	}

	async fn activate_local_session_with_identity(
		&self,
		entropy: RootEntropy,
		lite_username: Option<String>,
	) -> Result<(), AuthorityError> {
		let device_enc_public_key =
			self.wallet.device_encryption_secret().await?.map(device_enc_public_key);
		let activation = self.wallet.prepare_activation(entropy, lite_username)?;
		let permissions = self.services.permissions.invalidate_pending(None).await;
		// Locked until the new lookup is stored, so a clear in between stops it.
		let mut username_lookup =
			self.username_lookup.lock().expect("username lookup mutex poisoned");
		let session = self.change_activation(|| self.wallet.install(activation));
		drop(permissions);
		self.auth_state
			.connected(&connected_session_ui_info(&session, device_enc_public_key));

		let services = self.services.clone();
		let chain_storage = self.chain_storage.clone();
		let session_state = self.wallet.session_state();
		let auth_state = self.auth_state.clone();
		let wallet = self.wallet.clone();
		*username_lookup = Some(self.services.spawner.create_task(async move {
			if let Some(session_with_usernames) =
				apply_usernames(&services, chain_storage, &session_state, &session).await
			{
				let Ok(device_enc_secret) = wallet.device_encryption_secret().await else {
					return;
				};
				auth_state.connected(&connected_session_ui_info(
					&session_with_usernames,
					device_enc_secret.map(crate::runtime::device_enc_public_key),
				));
			}
		}));
		Ok(())
	}
}

/// Stores the usernames of `session`'s dotNS record on it and returns the
/// updated session. A session without a username gets them once the gateway
/// registers a name for one of its accounts; a lookup that fails then is
/// tried again after [`LOOKUP_RETRY_DELAY`].
///
/// `None` when another session replaced it, when it stays with the username
/// the host passed in, or when the gateway's records can no longer be watched.
async fn apply_usernames(
	services: &RuntimeServices,
	chain_storage: Arc<dyn WatchedStorage>,
	session_state: &SessionState,
	session: &SessionInfo,
) -> Option<SessionInfo> {
	if let Ok(Some(identity)) = look_up_identity(services, session).await {
		return store_usernames(session_state, session, identity);
	}
	if session.has_username() {
		return None;
	}
	let timer = chain_storage.timer();
	let mut registrations = watch_gateway_registrations(
		chain_storage,
		services.asset_hub_chain_genesis_hash(),
		session,
	);
	registrations.next().await?;
	loop {
		if session_state.current().as_ref() != Some(session) {
			return None;
		}
		match look_up_identity(services, session).await {
			Ok(Some(identity)) => {
				return store_usernames(session_state, session, identity);
			},
			Ok(None) => registrations.next().await?,
			Err(_) => timer.sleep(LOOKUP_RETRY_DELAY).await,
		}
	}
}

async fn look_up_identity(
	services: &RuntimeServices,
	session: &SessionInfo,
) -> Result<Option<DotnsIdentity>, String> {
	lookup_session_identity(
		&services.dotns_reads,
		&services.chain,
		services.asset_hub_chain_genesis_hash(),
		session,
	)
	.await
}

/// `session` with `identity`'s usernames, stored when it is still the current
/// session. `None` when another session replaced it.
fn store_usernames(
	session_state: &SessionState,
	session: &SessionInfo,
	identity: DotnsIdentity,
) -> Option<SessionInfo> {
	let (lite_username, full_username) = identity.into_usernames();
	let session_with_usernames = SessionInfo { lite_username, full_username, ..session.clone() };
	session_state
		.replace_session_if_current(session, session_with_usernames.clone())
		.then_some(session_with_usernames)
}
