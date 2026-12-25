//! dotNS identity lookup used to resolve usernames for a session.
//!
//! Usernames live in the dotNS contracts on Asset Hub. The gateway pallet
//! storage anchors the `DotnsPopController`. The protocol registry locates the
//! `StoreFactory`. The account's labels come from its `LabelStore` on the warm
//! path. On the cold path they come from its pending claim on the controller,
//! covering gateway-minted names before the user settles their store.
//!
//! All reads run at one best block over the core's legacy JSON-RPC connection,
//! with views as `ReviveApi_call` dry-runs. No chain metadata is needed.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;
#[cfg(target_arch = "wasm32")]
use web_time::Duration;

use std::sync::Arc;

use crate::{
	chain::{WatchedHead, WatchedStorage},
	chain_runtime::ChainRuntime,
	host_logic::{
		dotns_gateway::{
			DotnsError, DotnsIdentity, DotnsTransport, account_names_entry, classify_labels,
			discover_pop_controller, resolve_labels,
		},
		session::SessionInfo,
	},
	runtime::{dotns_lookup::DotnsLookup, services::DotnsReads},
	session_usernames::SessionUsernames,
};

use futures::{FutureExt, StreamExt, future::ready, pin_mut, stream::BoxStream};
use subxt::utils::{AccountId32, H256};
use tracing::{debug, instrument, warn};

/// Budget for the whole username resolution of one session: every attempt for
/// the identity account plus the root-key fallback share it, so a slow or dead
/// endpoint delays a login by at most this long.
const LOOKUP_BUDGET: Duration = Duration::from_secs(45);

/// Fills in missing usernames before installing a session.
/// Cached usernames are retained. Unavailable discovery, transport, or budget
/// leaves the session unchanged; disclosure callers must instead use
/// [`lookup_session_identity`] and propagate its errors.
#[instrument(skip_all, fields(runtime.method = "session.identity.resolve_with_chain"))]
pub async fn resolve_session_identity_with_chain(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: SessionInfo,
) -> SessionInfo {
	if session.has_username() {
		return session;
	}
	match lookup_session_identity(reads, chain, asset_hub_chain_genesis_hash, &session).await {
		Ok(Some(identity)) => {
			let (lite_username, full_username) = identity.into_usernames();
			SessionInfo { lite_username, full_username, ..session }
		},
		Ok(None) => session,
		Err(reason) => {
			warn!(%reason, "dotNS username resolution unavailable; installing unchanged session");
			session
		},
	}
}

/// Reads usernames regardless of the session's cached names. Only a deployed
/// gateway that reports no issued usernames permits the root-key fallback.
#[instrument(skip_all, fields(runtime.method = "session.identity.lookup_session"))]
async fn read_session_identity(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	accounts: &SessionAccounts,
) -> Result<SessionIdentityLookup, String> {
	if asset_hub_chain_genesis_hash == [0; 32] {
		return Err("dotNS username lookup unavailable: no Asset Hub configured".to_string());
	}

	let budget = futures_timer::Delay::new(LOOKUP_BUDGET).fuse();
	pin_mut!(budget);
	let lookup = async {
		let preferred_account = accounts.identity.unwrap_or(accounts.root);
		match lookup_with_retries(
			chain,
			asset_hub_chain_genesis_hash,
			preferred_account,
			"identity",
		)
		.await?
		{
			SessionIdentityLookup::NoUsername if preferred_account != accounts.root => {
				lookup_with_retries(
					chain,
					asset_hub_chain_genesis_hash,
					accounts.root,
					"root identity",
				)
				.await
			},
			identity => Ok(identity),
		}
	}
	.fuse();
	pin_mut!(lookup);
	futures::select! {
		outcome = lookup => outcome,
		() = budget => {
			Err("dotNS username lookup unavailable: resolution exceeded 45-second budget".to_string())
		}
	}
}

/// The accounts a username lookup reads, which together decide its answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionAccounts {
	/// The session's root key.
	pub(crate) root: [u8; 32],
	/// The session's identity account, when it has one.
	pub(crate) identity: Option<[u8; 32]>,
}

impl SessionAccounts {
	fn of(session: &SessionInfo) -> Self {
		Self { root: session.public_key, identity: session.identity_account_id }
	}
}

/// [`read_session_identity`] shared through `reads`, so lookups of one session
/// that overlap, such as host restoration and a product asking for a username,
/// read dotNS once between them. For disclosure, a missing gateway is
/// unavailable, not proof that the account has no issued username.
pub async fn lookup_session_identity(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> Result<Option<DotnsIdentity>, String> {
	lookup_accounts(reads, chain, asset_hub_chain_genesis_hash, SessionAccounts::of(session)).await
}

/// Reconciles cached usernames restored for this Asset Hub. A gateway storage
/// read that confirms there is no deployment clears names from another chain;
/// a failed read cannot establish that and leaves the cached names alone.
pub(super) async fn lookup_session_identity_for_restore(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> Result<Option<DotnsIdentity>, String> {
	let accounts = SessionAccounts::of(session);
	match lookup_accounts_shared(reads, chain, asset_hub_chain_genesis_hash, accounts).await? {
		SessionIdentityLookup::Found(identity) => Ok(Some(identity)),
		SessionIdentityLookup::NoUsername | SessionIdentityLookup::NoGateway => Ok(None),
	}
}

pub(crate) async fn lookup_accounts(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	accounts: SessionAccounts,
) -> Result<Option<DotnsIdentity>, String> {
	match lookup_accounts_shared(reads, chain, asset_hub_chain_genesis_hash, accounts).await? {
		SessionIdentityLookup::Found(identity) => Ok(Some(identity)),
		SessionIdentityLookup::NoUsername => Ok(None),
		SessionIdentityLookup::NoGateway => Err(
			"dotNS username lookup unavailable: dotNS gateway is not deployed on the configured Asset Hub"
				.to_string(),
		),
	}
}

async fn lookup_accounts_shared(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	accounts: SessionAccounts,
) -> Result<SessionIdentityLookup, String> {
	let chain = chain.clone();
	reads
		.identities
		.run(accounts.clone(), move || async move {
			read_session_identity(&chain, asset_hub_chain_genesis_hash, &accounts).await
		})
		.await
		.unwrap_or_else(|| Err("dotNS username lookup was cancelled".to_string()))
}

/// Yields when the gateway records a name for `session`'s identity account or
/// root key in `DotnsGateway.AccountNames`, and first when such a record exists
/// as the watch starts. The records are read at finalized heads, so a lookup at
/// the best block after an item includes the registration.
pub fn watch_gateway_registrations(
	chain_storage: Arc<dyn WatchedStorage>,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> BoxStream<'static, ()> {
	let accounts: Vec<(AccountId32,)> = [session.identity_account_id, Some(session.public_key)]
		.into_iter()
		.flatten()
		.map(|account| (AccountId32(account),))
		.collect();
	chain_storage
		.watch_entry_changes(
			H256(asset_hub_chain_genesis_hash),
			WatchedHead::Finalized,
			account_names_entry(),
			accounts,
		)
		.filter_map(|read| {
			ready(match read {
				Ok(records) => {
					records.changed.iter().any(|(_, record)| record.is_some()).then_some(())
				},
				Err(error) => {
					warn!(%error, "reading DotnsGateway.AccountNames failed");
					None
				},
			})
		})
		.boxed()
}

/// Maximum lookup attempts per account on transient failure. The first attempt
/// warms the Asset Hub connection, cached per genesis. A retry after a cold-start
/// timeout therefore usually resolves immediately.
const IDENTITY_LOOKUP_MAX_ATTEMPTS: usize = 3;

/// A completed chain read, before applying the caller's policy for an
/// undeployed gateway (restoration and explicit disclosure differ).
#[derive(Clone)]
pub(super) enum SessionIdentityLookup {
	Found(DotnsIdentity),
	NoUsername,
	NoGateway,
}

/// Looks up an account, retrying failed reads but not confirmed absence or a
/// missing gateway. No partial lookup result is applied to the session.
async fn lookup_with_retries(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	account: [u8; 32],
	label: &str,
) -> Result<SessionIdentityLookup, String> {
	for attempt in 1..=IDENTITY_LOOKUP_MAX_ATTEMPTS {
		match lookup_dotns_identity(chain, asset_hub_chain_genesis_hash, account).await {
			Ok(SessionIdentityLookup::Found(identity)) => {
				debug!(
					account = %crate::logging::Account::new(&account).in_full(),
					lite_username = ?identity.lite_username(),
					full_username = ?identity.full_username(),
					"dotNS {label} lookup found username"
				);
				return Ok(SessionIdentityLookup::Found(identity));
			},
			Ok(SessionIdentityLookup::NoUsername) => {
				debug!(
					account = %crate::logging::Account::new(&account).in_full(),
					"dotNS {label} lookup found no username"
				);
				return Ok(SessionIdentityLookup::NoUsername);
			},
			Ok(SessionIdentityLookup::NoGateway) => return Ok(SessionIdentityLookup::NoGateway),
			Err(reason) => {
				warn!(
					account = %crate::logging::Account::new(&account),
					attempt,
					reason = %reason.reason(),
					"dotNS {label} lookup failed"
				);
				if attempt == IDENTITY_LOOKUP_MAX_ATTEMPTS {
					return Err(format!(
						"dotNS {label} username lookup unavailable after {attempt} attempts: {reason}"
					));
				}
			},
		}
	}
	unreachable!("identity lookup always attempts at least once")
}

/// Resolves `account_id`'s usernames from the dotNS contracts at a fresh Asset
/// Hub head. Each step carries the lookup transport's own step timeout;
/// the caller's [`LOOKUP_BUDGET`] bounds the whole resolution.
#[instrument(skip_all, fields(runtime.method = "session.identity.lookup"))]
async fn lookup_dotns_identity(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	account_id: [u8; 32],
) -> Result<SessionIdentityLookup, DotnsError> {
	let mut lookup = DotnsLookup::at_best_block(chain, asset_hub_chain_genesis_hash).await?;
	let Some(controller) = discover_pop_controller(&mut lookup).await? else {
		return Ok(SessionIdentityLookup::NoGateway);
	};
	let labels = resolve_labels(&mut lookup, &controller, &account_id).await?;
	Ok(match classify_labels(&mut lookup, &controller, &account_id, labels).await? {
		Some(identity) => SessionIdentityLookup::Found(identity),
		None => SessionIdentityLookup::NoUsername,
	})
}

/// Resolve the account's Lite identity, requiring gateway ownership as well as PoP provenance.
pub(super) async fn lookup_local_identity(
	chain: &ChainRuntime,
	genesis: [u8; 32],
	account: [u8; 32],
) -> Result<Option<DotnsIdentity>, String> {
	let operation = async {
		let mut lookup = DotnsLookup::at_best_block(chain, genesis)
			.await
			.map_err(|error| error.reason())?;
		let controller = discover_pop_controller(&mut lookup)
			.await
			.map_err(|error| error.reason())?
			.ok_or("dotNS gateway is not deployed on the configured Asset Hub")?;
		let labels = resolve_labels(&mut lookup, &controller, &account)
			.await
			.map_err(|error| error.reason())?;
		let mut owned = Vec::new();
		for label in labels {
			if !crate::host_logic::dotns_gateway::is_dotted_lite_username(&label) {
				owned.push(label);
				continue;
			}
			let owner = lookup
				.storage(crate::host_logic::dotns_gateway::lite_label_owner_key(label.as_bytes()))
				.await
				.map_err(|error| error.reason())?;
			let Some(owner) = owner else { continue };
			let owner: [u8; 32] = owner
				.as_slice()
				.try_into()
				.map_err(|_| "DotnsGateway.LiteLabelOwner is not a 32-byte account")?;
			if owner == account {
				owned.push(label);
			}
		}
		classify_labels(&mut lookup, &controller, &account, owned)
			.await
			.map_err(|error| error.reason())
	}
	.fuse();
	let timeout = futures_timer::Delay::new(LOOKUP_BUDGET).fuse();
	pin_mut!(operation, timeout);
	futures::select! {
		result = operation => result,
		() = timeout => Err("dotNS identity lookup timed out".to_string()),
	}
}

/// Read the reservation timestamp from Asset Hub rather than the browser clock.
pub(super) async fn registration_timestamp(
	chain: &ChainRuntime,
	genesis: [u8; 32],
	_account: [u8; 32],
) -> Result<u64, String> {
	let mut lookup = DotnsLookup::at_best_block(chain, genesis)
		.await
		.map_err(|error| error.reason())?;
	let value = lookup
		.storage(crate::host_logic::dotns_gateway::timestamp_now_key())
		.await
		.map_err(|error| error.reason())?
		.ok_or("Timestamp.Now is unset")?;
	let millis: [u8; 8] = value.as_slice().try_into().map_err(|_| "Timestamp.Now is not a u64")?;
	Ok(u64::from_le_bytes(millis) / 1000)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
