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

use crate::{
	chain_runtime::ChainRuntime,
	host_logic::{
		dotns_gateway::{DotnsIdentity, classify_labels, discover_pop_controller, resolve_labels},
		session::SessionInfo,
	},
	runtime::{dotns_lookup::DotnsLookup, services::DotnsReads},
	session_usernames::SessionUsernames,
};

use futures::{FutureExt, pin_mut};
use tracing::{debug, instrument, warn};

/// Budget for the whole username resolution of one session: every attempt for
/// the identity account plus the root-key fallback share it, so a slow or dead
/// endpoint delays session installation by at most this long.
const LOOKUP_BUDGET: Duration = Duration::from_secs(45);

/// Fills in missing usernames by querying the dotNS contracts on Asset Hub.
/// Returns the session unchanged when it already carries a username.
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
		Some(identity) => {
			let (lite_username, full_username) = identity.into_usernames();
			SessionInfo { lite_username, full_username, ..session }
		},
		None => session,
	}
}

/// Reads `session`'s usernames from the dotNS contracts on Asset Hub, whatever
/// usernames it already carries. The identity account is tried first, then the
/// root key when the identity account holds no username. Returns `None` when
/// neither account holds a username or the lookup fails.
#[instrument(skip_all, fields(runtime.method = "session.identity.lookup_session"))]
async fn read_session_identity(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> Result<Option<DotnsIdentity>, String> {
	let budget = futures_timer::Delay::new(LOOKUP_BUDGET).fuse();
	pin_mut!(budget);
	let lookup = async {
		let preferred_account = session.identity_account_id.unwrap_or(session.public_key);
		match lookup_with_retries(
			chain,
			asset_hub_chain_genesis_hash,
			preferred_account,
			"identity",
		)
		.await
		{
			LookupOutcome::Found(identity) => Ok(Some(identity)),
			LookupOutcome::NoRecord if preferred_account != session.public_key => {
				match lookup_with_retries(
					chain,
					asset_hub_chain_genesis_hash,
					session.public_key,
					"root identity",
				)
				.await
				{
					LookupOutcome::Found(identity) => Ok(Some(identity)),
					LookupOutcome::NoRecord => Ok(None),
					LookupOutcome::Failed => Err("dotNS root username lookup unavailable".into()),
				}
			},
			LookupOutcome::NoRecord => Ok(None),
			LookupOutcome::Failed => Err("dotNS identity username lookup unavailable".into()),
		}
	}
	.fuse();
	pin_mut!(lookup);
	futures::select! {
		identity = lookup => identity,
		() = budget => {
			warn!(
				"dotNS username resolution ran out of budget; the session installs without one"
			);
			Err("dotNS username lookup unavailable: deadline elapsed".into())
		}
	}
}

/// The accounts a username lookup reads, which together decide its answer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionAccounts {
	/// The session's root key.
	root: [u8; 32],
	/// The session's identity account, when it has one.
	identity: Option<[u8; 32]>,
}

impl SessionAccounts {
	fn of(session: &SessionInfo) -> Self {
		Self { root: session.public_key, identity: session.identity_account_id }
	}
}

/// [`read_session_identity`] shared through `reads`, so lookups of one session
/// that overlap, such as a host activating the same session twice in a row or
/// products asking for a username together, read dotNS once between them.
pub async fn lookup_session_identity(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> Option<DotnsIdentity> {
	lookup_session_identity_checked(reads, chain, asset_hub_chain_genesis_hash, session)
		.await
		.ok()
		.flatten()
}

/// Share the lookup while keeping transport failure distinct from an absent name.
pub(super) async fn lookup_session_identity_checked(
	reads: &DotnsReads,
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	session: &SessionInfo,
) -> Result<Option<DotnsIdentity>, String> {
	let (chain, owned) = (chain.clone(), session.clone());
	reads
		.identities
		.run(SessionAccounts::of(session), move || async move {
			read_session_identity(&chain, asset_hub_chain_genesis_hash, &owned).await
		})
		.await
		.unwrap_or_else(|| Err("dotNS username lookup was cancelled".into()))
}

/// Maximum lookup attempts per account on transient failure. The first attempt
/// warms the Asset Hub connection, cached per genesis. A retry after a cold-start
/// timeout therefore usually resolves immediately.
const IDENTITY_LOOKUP_MAX_ATTEMPTS: usize = 3;

#[derive(Clone)]
enum LookupOutcome {
	/// A username record was found.
	Found(DotnsIdentity),
	/// The account has no usable owned dotNS username. Definitive, not worth a retry.
	NoRecord,
	/// The lookup failed transiently after exhausting retries.
	Failed,
}

/// Looks up `account`'s dotNS identity, retrying transient failures against the
/// warmed connection.
async fn lookup_with_retries(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	account: [u8; 32],
	label: &str,
) -> LookupOutcome {
	for attempt in 1..=IDENTITY_LOOKUP_MAX_ATTEMPTS {
		match lookup_dotns_identity(chain, asset_hub_chain_genesis_hash, account).await {
			Ok(Some(identity)) => {
				debug!(
					account = %crate::logging::Account::new(&account).in_full(),
					lite_username = ?identity.lite_username(),
					full_username = ?identity.full_username(),
					"dotNS {label} lookup found username"
				);
				return LookupOutcome::Found(identity);
			},
			Ok(None) => {
				debug!(
					account = %crate::logging::Account::new(&account).in_full(),
					"dotNS {label} lookup found no usable owned username"
				);
				return LookupOutcome::NoRecord;
			},
			Err(reason) => {
				// The debug lines above stay on the device, so they name the
				// account in full; this one does not.
				warn!(
					account = %crate::logging::Account::new(&account),
					attempt,
					%reason,
					"dotNS {label} lookup failed"
				);
			},
		}
	}
	LookupOutcome::Failed
}

/// Resolves `account_id`'s usernames from the dotNS contracts at a fresh Asset
/// Hub head. Each step carries the lookup transport's own step timeout; the caller's
/// [`LOOKUP_BUDGET`] bounds the whole resolution. Returns `None` when none of
/// the account's candidates is a usable owned username.
#[instrument(skip_all, fields(runtime.method = "session.identity.lookup"))]
async fn lookup_dotns_identity(
	chain: &ChainRuntime,
	asset_hub_chain_genesis_hash: [u8; 32],
	account_id: [u8; 32],
) -> Result<Option<DotnsIdentity>, String> {
	let lookup = async {
		let mut lookup = DotnsLookup::at_best_block(chain, asset_hub_chain_genesis_hash)
			.await
			.map_err(|error| error.reason())?;
		let controller = discover_pop_controller(&mut lookup)
			.await
			.map_err(|error| error.reason())?
			.ok_or("dotNS gateway is not deployed on the configured Asset Hub")?;
		let labels = resolve_labels(&mut lookup, &controller, &account_id)
			.await
			.map_err(|error| error.reason())?;
		classify_labels(&mut lookup, &controller, &account_id, labels)
			.await
			.map_err(|error| error.reason())
	}
	.fuse();
	pin_mut!(lookup);
	lookup.await
}

/// Confirm a Lite username on the selected account, not on the wallet root.
pub(super) async fn lookup_local_identity(
	chain: &ChainRuntime,
	genesis: [u8; 32],
	account: [u8; 32],
) -> Result<Option<DotnsIdentity>, String> {
	use crate::host_logic::dotns_gateway::{
		DotnsTransport, is_dotted_lite_username, lite_label_owner_key,
	};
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
			if !is_dotted_lite_username(&label) {
				continue;
			}
			let Some(owner) = lookup
				.storage(lite_label_owner_key(label.as_bytes()))
				.await
				.map_err(|error| error.reason())?
			else {
				continue;
			};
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
		() = timeout => Err("dotNS identity lookup timed out".into()),
	}
}

/// Timestamp on the block where Asset Hub evaluates the reservation.
pub(super) async fn registration_timestamp(
	chain: &ChainRuntime,
	genesis: [u8; 32],
) -> Result<u64, String> {
	use crate::host_logic::dotns_gateway::{DotnsTransport, timestamp_now_key};
	let mut lookup = DotnsLookup::at_best_block(chain, genesis)
		.await
		.map_err(|error| error.reason())?;
	let value = lookup
		.storage(timestamp_now_key())
		.await
		.map_err(|error| error.reason())?
		.ok_or("Timestamp.Now is unset")?;
	let millis = value.as_slice().try_into().map_err(|_| "Timestamp.Now is not a u64")?;
	Ok(u64::from_le_bytes(millis) / 1000)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
