//! Lite-username attestation against the identity backend.
//!
//! Fetches the backend verifier. Builds the client proofs
//! (`truapi::host_logic::attestation`), including the dotNS gateway
//! reservation signature timestamped with Asset Hub chain time. POSTs them to
//! `/usernames`. Polls the dotNS contracts on Asset Hub until the lite username
//! lands.
//!
//! Registers the signing host's RFC-0028 `peopl.<suffix>` identity account. The paired
//! host can then resolve its username via `get_user_id`.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
	collections::BTreeSet,
	sync::{Arc, Mutex, Weak},
};
use tracing::{debug, warn};
use truapi::{
	LocalIdentityContext, SigningHostRuntime,
	host_logic::{
		attestation::{
			SIGNING_CONTEXT_CONSTANT, SigningContexts, build_lite_registration,
			signing_context_from_constant,
		},
		dotns_gateway::{MAX_BASE_LABEL_LEN, MIN_PERSON_LABEL_LEN, is_registrable_full_label},
		product_account::{
<<<<<<< ours
			ProductAccountError, SR25519_SIGNING_CONTEXT, personhood_product_id,
			product_public_key_to_address,
||||||| base
			ProductAccountError, SR25519_SIGNING_CONTEXT, derive_identity_keypair,
			derive_root_keypair_from_entropy, identity_product_id, product_public_key_to_address,
=======
			ProductAccountError, derive_identity_keypair, derive_root_keypair_from_entropy,
			identity_product_id, product_public_key_to_address,
>>>>>>> theirs
		},
		root_entropy::RootEntropy,
	},
	latest::GenericError,
	platform::IdentityBackendHost,
	statement_allowance as alloc,
};

use crate::{
	accounts::IdentityDerivationError, chain::CliChainProvider, dotns_read::AssetHubReader,
	network::Stack,
};

/// Env var carrying an optional bearer token for the identity backend.
/// Set it to reuse a token minted elsewhere. Unset, the CLI runs the sr25519
/// auth handshake itself ([`backend_token`]).
pub const IDENTITY_BACKEND_TOKEN_ENV: &str = "HOST_CLI_IDENTITY_BACKEND_TOKEN";

#[derive(derive_more::Display, derive_more::Error, derive_more::From, Debug)]
#[display("backend auth identity derivation failed")]
struct BackendIdentityDerivationError(ProductAccountError);

#[derive(derive_more::Display, derive_more::Error, derive_more::From, Debug)]
#[display("invalid entropy")]
struct RootKeyDerivationError(ProductAccountError);

/// Access tokens for the username routes, keyed by backend and authenticated
/// account. The backend requires a username registration's candidate account
/// to be the JWT subject, so a token must never cross candidate identities.
static BACKEND_TOKENS: Mutex<Vec<CachedBackendToken>> = Mutex::new(Vec::new());

#[derive(Clone)]
struct CachedBackendToken {
	backend_base: String,
	auth_client_id: [u8; 32],
	value: String,
}

#[derive(Clone, PartialEq)]
enum BackendTokenSource {
	Environment,
	Cache,
}

#[derive(Clone)]
struct BackendToken {
	value: String,
	source: BackendTokenSource,
	auth_client_id: [u8; 32],
}

/// The same backend handshake serves one-shot commands and a fenced Host session.
enum BackendAuth<'a> {
	Entropy { entropy: &'a [u8], network_suffix: &'a str },
	Session { runtime: &'a SigningHostRuntime, context: LocalIdentityContext },
}

impl BackendAuth<'_> {
	fn ensure_current(&self) -> Result<()> {
		if let Self::Session { runtime, context } = self {
			let current =
				runtime.local_identity_context().map_err(|err| anyhow::anyhow!(err.reason))?;
			if current.activation_id != context.activation_id ||
				current.identity_account_id != context.identity_account_id
			{
				bail!("identity backend session changed");
			}
		}
		Ok(())
	}

	fn client_id(&self) -> Result<[u8; 32]> {
		self.ensure_current()?;
		match self {
			Self::Entropy { entropy, network_suffix } => {
				Ok(derive_identity_keypair(entropy, network_suffix)
					.map_err(BackendIdentityDerivationError::from)?
					.public
					.to_bytes())
			},
			Self::Session { context, .. } => {
				decode_backend_account_id(&context.identity_account_id)
			},
		}
	}

	fn sign_challenge(&self, challenge: &[u8]) -> Result<([u8; 32], [u8; 64])> {
		self.ensure_current()?;
		match self {
			Self::Entropy { entropy, network_suffix } => {
				truapi::host_logic::attestation::sign_backend_challenge(
					entropy,
					network_suffix,
					challenge,
					b"{}",
				)
				.map_err(BackendIdentityDerivationError::from)
				.map_err(Into::into)
			},
			Self::Session { runtime, context } => {
				let proof = runtime
					.local_identity_auth_proof(&context.activation_id, challenge)
					.map_err(|err| anyhow::anyhow!(err.reason))?;
				if proof.len() != 96 {
					bail!("identity backend auth proof has invalid length");
				}
				Ok((proof[..32].try_into()?, proof[32..].try_into()?))
			},
		}
	}
}

/// Bearer token for the identity backend's username routes.
///
/// The explicit env token wins. Otherwise the CLI completes the backend's
/// `challenges` → `token` sr25519 handshake as the mnemonic's RFC-0022
/// `peopl.<suffix>` account 0 on the network being attested. Since
/// device-uniqueness-backend#77, `POST /usernames` rejects a JWT whose subject
/// differs from `candidateAccountId`.
async fn backend_token(
	client: &reqwest::Client,
	backend_base: &str,
<<<<<<< ours
	auth_entropy: &RootEntropy,
	network_suffix: &str,
||||||| base
	auth_entropy: &[u8],
	network_suffix: &str,
=======
	auth: &BackendAuth<'_>,
>>>>>>> theirs
) -> Result<BackendToken> {
<<<<<<< ours
	let auth_client_id = auth_entropy
		.derive_identity_keypair(network_suffix)
		.map_err(BackendIdentityDerivationError::from)?
		.public
		.to_bytes();
||||||| base
	let auth_client_id = derive_identity_keypair(auth_entropy, network_suffix)
		.map_err(BackendIdentityDerivationError::from)?
		.public
		.to_bytes();
=======
	let auth_client_id = auth.client_id()?;
>>>>>>> theirs
	if let Ok(token) = std::env::var(IDENTITY_BACKEND_TOKEN_ENV) &&
		!token.trim().is_empty()
	{
		return Ok(BackendToken {
			value: token.trim().to_string(),
			source: BackendTokenSource::Environment,
			auth_client_id,
		});
	}
	let cached = BACKEND_TOKENS
		.lock()
		.expect("backend token cache mutex poisoned")
		.iter()
		.find(|token| token.backend_base == backend_base && token.auth_client_id == auth_client_id)
		.map(|token| token.value.clone());
	if let Some(token) = cached {
		return Ok(BackendToken {
			value: token,
			source: BackendTokenSource::Cache,
			auth_client_id,
		});
	}
	let token = mint_backend_token(client, backend_base, auth).await?;
	auth.ensure_current()?;
	let token = {
		let mut tokens = BACKEND_TOKENS.lock().expect("backend token cache mutex poisoned");
		if let Some(existing) = tokens.iter().find(|token| {
			token.backend_base == backend_base && token.auth_client_id == auth_client_id
		}) {
			existing.value.clone()
		} else {
			tokens.push(CachedBackendToken {
				backend_base: backend_base.to_string(),
				auth_client_id,
				value: token.clone(),
			});
			token
		}
	};
	Ok(BackendToken { value: token, source: BackendTokenSource::Cache, auth_client_id })
}

fn evict_rejected_backend_token(backend_base: &str, auth_client_id: &[u8; 32], rejected: &str) {
	BACKEND_TOKENS
		.lock()
		.expect("backend token cache mutex poisoned")
		.retain(|token| {
			token.backend_base != backend_base ||
				token.auth_client_id != *auth_client_id ||
				token.value != rejected
		});
}

/// Runs the backend's auth handshake and returns its access JWT.
async fn mint_backend_token(
	client: &reqwest::Client,
	backend_base: &str,
<<<<<<< ours
	auth_entropy: &RootEntropy,
	network_suffix: &str,
||||||| base
	auth_entropy: &[u8],
	network_suffix: &str,
=======
	auth: &BackendAuth<'_>,
>>>>>>> theirs
) -> Result<String> {
	let url = format!("{backend_base}/auth/challenges");
	let body: Value = client
		.post(&url)
		.json(&json!({}))
		.send()
		.await
		.with_context(|| format!("POST {url}"))?
		.error_for_status()?
		.json()
		.await
		.context("decoding challenge response")?;
	let challenge = body
		.get("challenge")
		.and_then(Value::as_str)
		.context("challenge response missing 'challenge' field")?
		.to_string();
	let challenge_bytes = BASE64.decode(&challenge).context("challenge is not valid base64")?;

<<<<<<< ours
	let keypair = auth_entropy
		.derive_identity_keypair(network_suffix)
		.map_err(BackendIdentityDerivationError::from)?;
	let client_id = keypair.public.to_bytes();

	// The proof signs SHA256(challenge || clientId || SHA256(body)). It must
	// cover the exact bytes the request carries, so the body is serialized once.
||||||| base
	let keypair = derive_identity_keypair(auth_entropy, network_suffix)
		.map_err(BackendIdentityDerivationError::from)?;
	let client_id = keypair.public.to_bytes();

	// The proof signs SHA256(challenge || clientId || SHA256(body)). It must
	// cover the exact bytes the request carries, so the body is serialized once.
=======
>>>>>>> theirs
	let payload = b"{}";
	let (client_id, proof) = auth.sign_challenge(&challenge_bytes)?;

	let url = format!("{backend_base}/auth/token");
	let response = client
		.post(&url)
		.header("Auth-ClientId", BASE64.encode(client_id))
		.header("Auth-ClientProof", BASE64.encode(proof))
		.header("Auth-Challenge", &challenge)
		.header(reqwest::header::CONTENT_TYPE, "application/json")
		.body(payload.as_slice())
		.send()
		.await
		.with_context(|| format!("POST {url}"))?;
	let status = response.status();
	let body = response.text().await.unwrap_or_default();
	if !status.is_success() {
		bail!("identity backend auth handshake failed ({status}): {body}");
	}
	let body: Value = serde_json::from_str(&body).context("decoding token response")?;
	let token = body
		.get("token")
		.and_then(Value::as_str)
		.context("token response missing 'token' field")?;
	debug!("minted identity backend access token");
	Ok(token.to_string())
}

/// Send one authenticated backend request. A cached token can expire while an
/// interactive host stays open, so a 401 evicts it, re-runs the authentication
/// handshake, and retries the request once. An explicit environment token is
/// never silently replaced.
async fn send_with_backend_auth<F>(
	client: &reqwest::Client,
	backend_base: &str,
<<<<<<< ours
	auth_entropy: &RootEntropy,
	network_suffix: &str,
||||||| base
	auth_entropy: &[u8],
	network_suffix: &str,
=======
	auth: &BackendAuth<'_>,
>>>>>>> theirs
	request: F,
) -> Result<reqwest::Response>
where
	F: Fn(&str) -> reqwest::RequestBuilder,
{
	let token = backend_token(client, backend_base, auth).await?;
	auth.ensure_current()?;
	let response = request(&token.value).send().await?;
	auth.ensure_current()?;
	if response.status() != reqwest::StatusCode::UNAUTHORIZED ||
		token.source == BackendTokenSource::Environment
	{
		return Ok(response);
	}

	warn!(backend = %backend_base, "identity backend rejected cached token; authenticating again");
	evict_rejected_backend_token(backend_base, &token.auth_client_id, &token.value);
	let refreshed = backend_token(client, backend_base, auth)
		.await
		.context("refresh identity backend token after 401 Unauthorized")?;
	auth.ensure_current()?;
	let response = request(&refreshed.value).send().await?;
	auth.ensure_current()?;
	Ok(response)
}

/// Inputs for one attestation run.
pub struct AttestConfig<'a> {
	/// The network whose identity backend takes the registration, whose People
	/// and Asset Hub give the signing contexts, and whose Asset Hub serves the
	/// reservation timestamp and the dotNS username poll.
	pub network: &'a Stack,
	/// BIP-39 entropy of the signing host's root account.
	pub entropy: RootEntropy,
	/// Requested lite username base (6+ lowercase letters, no digits).
	pub username_base: String,
	/// Optional base name to queue on dotNS for a later full-person claim.
	pub reserved_username: Option<String>,
}

/// Check whether a lite username base is available through the identity
/// backend. The username must be the base form without the digit suffix.
pub async fn lite_username_available(
	network: &Stack,
	auth_entropy: &RootEntropy,
	username_base: &str,
) -> Result<bool> {
	let backend_base = network.identity_backend();
	let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
	let url = format!("{backend_base}/usernames/available");
	let body = json!({ "usernames": [username_base] });
	let response = send_with_backend_auth(
		&client,
		backend_base,
		&BackendAuth::Entropy { entropy: auth_entropy, network_suffix: network.tld() },
		|token| client.post(&url).bearer_auth(token).json(&body),
	)
	.await
	.with_context(|| format!("POST {url}"))?;
	let status = response.status();
	if !status.is_success() {
		let text = response.text().await.unwrap_or_default();
		bail!("username availability check failed for {username_base} ({status}): {text}");
	}
	let body: Value = response.json().await.context("decoding availability response")?;
	Ok(availability_status(&body, username_base) == Some("AVAILABLE"))
}

/// Reads one base's status out of the availability response, a flat
/// `{base: "AVAILABLE" | …}` map.
fn availability_status<'a>(body: &'a Value, username_base: &str) -> Option<&'a str> {
	body.get(username_base)
		.and_then(Value::as_str)
		.or_else(|| body.get("value")?.get(username_base)?.get("status")?.as_str())
}

/// Registers (or confirms) the signing host's lite username. Waits until the
/// dotNS contracts on Asset Hub record it. Returns the lite username assigned on
/// chain, including its discriminator.
pub async fn attest(config: &AttestConfig<'_>) -> Result<String> {
	let backend_base = config.network.identity_backend();
	let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;

	let mut reader = AssetHubReader::connect(config.network).await?;
	// Timestamping the reservation signature with Asset Hub chain time. The
	// gateway rejects values ahead of the chain.
	let signed_at = reader.timestamp_secs().await.context("read Asset Hub Timestamp.Now")?;

	// A reserved base name that is already registered can never be claimed,
	// yet the reservation would hold that stem's queue for the whole
	// reservation window; neither the backend nor the gateway checks it. Ask
	// the registrar first.
	if let Some(reserved) = config.reserved_username.as_deref() {
		if !is_registrable_full_label(reserved) {
			bail!(
				"reserved username {reserved:?} is not a reservable base label (lowercase ASCII \
                 letters only, {MIN_PERSON_LABEL_LEN} to {MAX_BASE_LABEL_LEN} bytes); the \
                 gateway would reject the whole attestation"
			);
		}
		if !reader.label_available(reserved).await? {
			bail!(
				"reserved username {reserved:?} is already registered on dotNS; a reservation \
                 for it could never be claimed and would lock the stem's reservation queue"
			);
		}
	}

	let chains = CliChainProvider::new(config.network);
	let people_signing_context =
		signing_context_of(&chains, config.network.genesis().people, PEOPLE_LITE_PALLET).await?;
	let asset_hub_signing_context =
		signing_context_of(&chains, config.network.genesis().asset_hub, DOTNS_GATEWAY_PALLET)
			.await?;
	let verifier = fetch_verifier(&client, backend_base).await?;
	let registration = build_lite_registration(
		&config.entropy,
		config.network.tld(),
		verifier,
		&config.username_base,
		config.reserved_username.as_deref(),
		signed_at,
		SigningContexts { people: people_signing_context, asset_hub: asset_hub_signing_context },
	)
	.map_err(|reason| anyhow::anyhow!("failed to build registration params: {reason}"))?;
	debug!(
		candidate = %registration.candidate_account_id,
		"attesting lite username '{}'",
		config.username_base
	);

	submit_registration(&client, config, signed_at, &registration).await?;

	let lite_username =
		wait_for_lite_username(&mut reader, &registration.candidate_public_key).await?;
	debug!("lite username registered and confirmed on-chain");
	Ok(lite_username)
}

/// The pallet that checks the candidate and consumer registration signatures.
const PEOPLE_LITE_PALLET: &str = "PeopleLite";
/// The pallet that checks the dotNS reservation signature.
const DOTNS_GATEWAY_PALLET: &str = "DotnsGateway";

/// The signing context `pallet` on the chain `genesis_hash` names checks account
/// signatures in, read from its `SigningContext` constant. `None` means the
/// message alone.
async fn signing_context_of(
	chains: &CliChainProvider,
	genesis_hash: [u8; 32],
	pallet: &str,
) -> Result<Option<[u8; 32]>> {
	let location = chains.location(genesis_hash);
	let rpc = alloc::rpc::RpcClient::new(
		chains
			.rpc_client(genesis_hash)
			.await
			.with_context(|| format!("connect to the chain holding {pallet} ({location})"))?,
	);
	let metadata = alloc::fetch_metadata(&rpc)
		.await
		.with_context(|| format!("read {pallet} metadata from {location}"))?;
	Ok(signing_context_from_constant(metadata.constant(pallet, SIGNING_CONTEXT_CONSTANT)))
}

/// Resolves the on-chain lite username for an already-attested signer: the
/// discriminated `name.NN` the dotNS contracts hold for its identity account,
/// whatever base the account record asked for.
pub async fn registered_lite_username(network: &Stack, entropy: &RootEntropy) -> Result<String> {
	let identity = entropy
		.derive_identity_keypair(network.tld())
		.map_err(IdentityDerivationError::from)?;
	let mut reader = AssetHubReader::connect(network).await?;
	reader
		.dotns_identity(&identity.public.to_bytes())
		.await?
		.and_then(|identity| identity.into_lite_username())
		.context("attested signer has no dotNS lite username")
}

<<<<<<< ours
/// Resolve an existing full-person or Lite dotNS identity when one exists.
/// An unlabeled account is a valid result and can still back a local session.
pub async fn lookup_registered_username(
	network: &Stack,
	entropy: &RootEntropy,
) -> Result<Option<String>> {
	let identity = entropy
		.derive_identity_keypair(network.tld())
		.map_err(IdentityDerivationError::from)?;
||||||| base
/// Resolve an existing full-person or Lite dotNS identity when one exists.
/// An unlabeled account is a valid result and can still back a local session.
pub async fn lookup_registered_username(network: &Stack, entropy: &[u8]) -> Result<Option<String>> {
	let identity =
		derive_identity_keypair(entropy, network.tld()).map_err(IdentityDerivationError::from)?;
=======
/// Resolve the optional dotNS mirror for an existing full-person or Lite signer.
/// Import inspection separately falls back to the backend's exact identity record.
pub async fn lookup_registered_username(network: &Stack, entropy: &[u8]) -> Result<Option<String>> {
	let identity =
		derive_identity_keypair(entropy, network.tld()).map_err(IdentityDerivationError::from)?;
>>>>>>> theirs
	let mut reader = AssetHubReader::connect(network).await?;
	let identity = reader.dotns_identity(&identity.public.to_bytes()).await?;
	Ok(identity.map(|identity| identity.primary_username().to_owned()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsernameSearchPage {
	usernames: Vec<UsernameSearchItem>,
	#[serde(deserialize_with = "Option::<String>::deserialize")]
	next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UsernameSearchItem {
	account_id: String,
	username: String,
	status: String,
}

/// A runtime-local provider: secrets stay in the active signing Host, and a
/// weak reference avoids a provider/runtime ownership cycle.
pub struct CliIdentityBackendHost {
	runtime: Weak<SigningHostRuntime>,
	people_genesis: [u8; 32],
	backend_base: String,
	client: reqwest::Client,
}

impl CliIdentityBackendHost {
	pub fn new(runtime: &Arc<SigningHostRuntime>, network: &Stack) -> Result<Self> {
		Ok(Self {
			runtime: Arc::downgrade(runtime),
			people_genesis: network.genesis().people,
			backend_base: network.identity_backend().to_owned(),
			client: reqwest::Client::builder()
				.timeout(Duration::from_secs(30))
				.redirect(reqwest::redirect::Policy::none())
				.build()?,
		})
	}

	async fn candidates(&self, username: &str, people_genesis: [u8; 32]) -> Result<Vec<[u8; 32]>> {
		const LIMIT: usize = 32;
		if people_genesis != self.people_genesis {
			bail!("identity backend is not configured for the requested People network");
		}
		if self.backend_base.trim().is_empty() {
			bail!("identity backend is not configured");
		}
		if !is_registrable_full_label(username) {
			bail!("identity backend requires an exact full username");
		}
		let runtime = self.runtime.upgrade().context("identity backend Host is unavailable")?;
		let context =
			runtime.local_identity_context().map_err(|err| anyhow::anyhow!(err.reason))?;
		let auth = BackendAuth::Session { runtime: &runtime, context };
		let mut cursor = None;
		let mut seen_cursors = BTreeSet::new();
		let mut candidates = BTreeSet::new();
		for _ in 0..LIMIT {
			let page = search_backend_page(
				&self.client,
				&self.backend_base,
				&auth,
				username,
				"32",
				cursor.as_deref(),
			)
			.await?;
			if page.usernames.len() > LIMIT {
				bail!("identity backend exceeded the username search page limit");
			}
			if page.usernames.is_empty() && page.next_cursor.is_some() {
				bail!("identity backend returned an incomplete username search page");
			}
			for item in page.usernames {
				let account = decode_backend_account_id(&item.account_id)?;
				if item.status == "ASSIGNED" && item.username == username {
					candidates.insert(account);
					if candidates.len() > LIMIT {
						bail!("identity backend exceeded the username candidate limit");
					}
				}
			}
			auth.ensure_current()?;
			match page.next_cursor {
				None => return Ok(candidates.into_iter().collect()),
				Some(next) => {
					if next.trim().is_empty() || !seen_cursors.insert(next.clone()) {
						bail!(
							"identity backend returned an empty or repeated username search cursor"
						);
					}
					cursor = Some(next);
				},
			}
		}
		bail!("identity backend username search is incomplete after 32 pages")
	}
}

#[async_trait::async_trait]
impl IdentityBackendHost for CliIdentityBackendHost {
	async fn identity_username_candidates(
		&self,
		username: String,
		people_chain_genesis_hash: [u8; 32],
	) -> Result<Vec<[u8; 32]>, GenericError> {
		self.candidates(&username, people_chain_genesis_hash)
			.await
			.map_err(|err| GenericError { reason: format!("{err:#}") })
	}
}

fn decode_backend_account_id(account: &str) -> Result<[u8; 32]> {
	let encoded = account
		.strip_prefix("0x")
		.context("identity backend AccountId32 must be 0x-prefixed hexadecimal")?;
	let mut bytes = [0; 32];
	hex::decode_to_slice(encoded, &mut bytes)
		.context("identity backend returned a malformed AccountId32")?;
	Ok(bytes)
}

async fn search_backend_page(
	client: &reqwest::Client,
	backend_base: &str,
	auth: &BackendAuth<'_>,
	prefix: &str,
	limit: &str,
	cursor: Option<&str>,
) -> Result<UsernameSearchPage> {
	let url = format!("{backend_base}/usernames/search");
	let mut query = vec![("prefix", prefix), ("limit", limit)];
	if let Some(cursor) = cursor {
		query.push(("cursor", cursor));
	}
	let response = send_with_backend_auth(client, backend_base, auth, |token| {
		client.get(&url).bearer_auth(token).query(&query)
	})
	.await
	.with_context(|| format!("GET {url} for prefix {prefix:?}"))?;
	let status = response.status();
	if !status.is_success() {
		bail!("identity backend username search failed ({status})");
	}
	let page = response
		.json()
		.await
		.context("decode identity backend username search response")?;
	auth.ensure_current()?;
	Ok(page)
}

/// Reverse-resolve an assigned username from the identity backend.
///
/// The backend does not currently expose an account-indexed route. Its search
/// route is cursor-paginated and prefix-only, so imports search each valid
/// initial letter and retain only rows whose candidate account is the mnemonic's
/// `peopl.<suffix>` identity on this network. The bearer token exempts these calls
/// from the unauthenticated proof-of-compute challenge.
pub async fn lookup_backend_username(
	network: &Stack,
	auth_entropy: &RootEntropy,
	candidate_account_id: &str,
) -> Result<Option<String>> {
	const SEARCH_CONCURRENCY: usize = 4;

	let client = reqwest::Client::builder().timeout(Duration::from_secs(30)).build()?;
	let matches = stream::iter(b'a'..=b'z')
		.map(|initial| {
			search_backend_prefix(
				&client,
				network,
				auth_entropy,
				candidate_account_id,
				char::from(initial),
			)
		})
		.buffer_unordered(SEARCH_CONCURRENCY)
		.try_collect::<Vec<_>>()
		.await?;
	let matches = matches.into_iter().flatten().collect::<BTreeSet<_>>();

	match matches.len() {
		0 => Ok(None),
		1 => Ok(matches.into_iter().next()),
		_ => {
			bail!(
				"identity backend returned multiple assigned usernames for {candidate_account_id}: {}",
				matches.into_iter().collect::<Vec<_>>().join(", ")
			)
		},
	}
}

async fn search_backend_prefix(
	client: &reqwest::Client,
	network: &Stack,
	auth_entropy: &RootEntropy,
	candidate_account_id: &str,
	initial: char,
) -> Result<Vec<String>> {
	const PAGE_LIMIT: &str = "1000";

	let backend_base = network.identity_backend();
	let auth = BackendAuth::Entropy { entropy: auth_entropy, network_suffix: network.tld() };
	let prefix = initial.to_string();
	let mut cursor = None;
	let mut seen_cursors = BTreeSet::new();
	let mut matches = Vec::new();
	loop {
		let page = search_backend_page(
			client,
			backend_base,
			&auth,
			&prefix,
			PAGE_LIMIT,
			cursor.as_deref(),
		)
		.await?;
		matches.extend(matching_assigned_usernames(page.usernames, candidate_account_id));

		let Some(next) = page.next_cursor else {
			break;
		};
		if !seen_cursors.insert(next.clone()) {
			bail!("identity backend username search repeated cursor {next:?}");
		}
		cursor = Some(next);
	}
	Ok(matches)
}

fn matching_assigned_usernames(
	items: Vec<UsernameSearchItem>,
	candidate_account_id: &str,
) -> impl Iterator<Item = String> {
	let candidate_account_id = candidate_account_id.to_string();
	items
		.into_iter()
		.filter(move |item| item.status == "ASSIGNED" && item.account_id == candidate_account_id)
		.map(|item| normalize_searched_username(&item.username))
}

/// `/usernames/search` decodes the discriminator as a number and therefore
/// renders `01` as `1`. V1 Lite usernames always use exactly two digits.
fn normalize_searched_username(username: &str) -> String {
	let Some((base, digits)) = username.rsplit_once('.') else {
		return username.to_string();
	};
	let Ok(digits) = digits.parse::<u8>() else {
		return username.to_string();
	};
	if !(1..=99).contains(&digits) {
		return username.to_string();
	}
	format!("{base}.{digits:02}")
}

/// Probes the dotNS contracts for the bare root and the network's RFC-0022
/// `peopl.<suffix>` identity account. Prints any recorded usernames. Used to
/// confirm a pre-onboarded account.
pub async fn check_identity(network: &Stack, entropy: &RootEntropy) -> Result<()> {
	let root = entropy.derive_root_keypair().map_err(RootKeyDerivationError::from)?;
	let identity = entropy
		.derive_identity_keypair(network.tld())
		.map_err(IdentityDerivationError::from)?;
	let mut reader = AssetHubReader::connect(network).await?;
	let identity_path =
		format!("//product//{}/index_bytes(0)", personhood_product_id(network.tld()));

	for (label, public) in
		[("<root>", root.public.to_bytes()), (identity_path.as_str(), identity.public.to_bytes())]
	{
		let address = product_public_key_to_address(public);
		match reader.dotns_identity(&public).await {
			Ok(Some(identity)) => {
				let username = identity.primary_username();
				println!("IDENTITY_FOUND path={label} account={address} username={username}")
			},
			Ok(None) => println!("IDENTITY_NONE path={label} account={address}"),
			Err(err) => println!("IDENTITY_ERROR path={label} account={address} error={err:#}"),
		}
	}
	Ok(())
}

async fn fetch_verifier(client: &reqwest::Client, backend_base: &str) -> Result<[u8; 32]> {
	let url = format!("{backend_base}/attester");
	let body: Value = client
		.get(&url)
		.send()
		.await
		.with_context(|| format!("GET {url}"))?
		.error_for_status()?
		.json()
		.await
		.context("decoding attester response")?;
	let hex_value = body
		.get("attester")
		.and_then(Value::as_str)
		.context("attester response missing 'attester' field")?;
	let bytes = hex::decode(hex_value.strip_prefix("0x").unwrap_or(hex_value))
		.context("attester is not valid hex")?;
	<[u8; 32]>::try_from(bytes)
		.map_err(|bytes| anyhow::anyhow!("attester must be 32 bytes, got {}", bytes.len()))
}

/// `POST /usernames` for `reg`, authenticated as the candidate account the
/// registration was built for (`config.entropy` on `config.network`).
async fn submit_registration(
	client: &reqwest::Client,
	config: &AttestConfig<'_>,
	signed_at: u64,
	reg: &truapi::host_logic::attestation::LiteRegistration,
) -> Result<()> {
	let backend_base = config.network.identity_backend();
	let url = format!("{backend_base}/usernames");
	let body =
		reg.request_body(&config.username_base, config.reserved_username.as_deref(), signed_at);
	let response = send_with_backend_auth(
		client,
		backend_base,
		&BackendAuth::Entropy { entropy: &config.entropy, network_suffix: config.network.tld() },
		|token| client.post(&url).bearer_auth(token).json(&body),
	)
	.await
	.with_context(|| format!("POST {url}"))?;
	let status = response.status();
	if status.is_success() {
		let text = response.text().await.unwrap_or_default();
		debug!(%status, body = %text, "POST /usernames accepted");
		return Ok(());
	}
	let text = response.text().await.unwrap_or_default();
	// Already-registered is a soft success; the on-chain poll confirms it.
	if text.contains("already") || text.contains("AlreadyRegistered") || text.contains("duplicate")
	{
		warn!(%status, body = %text, "username already registered; confirming on-chain");
		return Ok(());
	}
	bail!("username registration failed ({status}): {text}");
}

async fn wait_for_lite_username(
	reader: &mut AssetHubReader,
	candidate: &[u8; 32],
) -> Result<String> {
	// First-time lite registration is backend-async and can lag the HTTP
	// response. The record is permanent once written. Later runs therefore
	// resolve on the first poll.
	const MAX_ATTEMPTS: usize = 30;
	for attempt in 1..=MAX_ATTEMPTS {
		match reader
			.dotns_identity(candidate)
			.await
			.map(|identity| identity.and_then(|identity| identity.into_lite_username()))
		{
			Ok(Some(lite_username)) => {
				crate::terminal_ui::update_activity(
					"signer",
					"Setting up signer",
					Some("dotNS identity ready".to_string()),
					crate::terminal_ui::ActivityState::Running,
				);
				return Ok(lite_username);
			},
			Ok(_) => {
				crate::terminal_ui::update_activity(
					"signer",
					"Setting up signer",
					Some(format!("Waiting for dotNS username · attempt {attempt}/{MAX_ATTEMPTS}")),
					crate::terminal_ui::ActivityState::Running,
				);
				debug!("dotNS username poll {attempt}/{MAX_ATTEMPTS}: empty");
			},
			Err(err) => {
				warn!(err = %format!("{err:#}"), "dotNS username poll attempt {attempt} failed")
			},
		}
		if attempt < MAX_ATTEMPTS {
			tokio::time::sleep(Duration::from_secs(4)).await;
		}
	}
	bail!("dotNS username did not appear on Asset Hub after attestation")
}

#[cfg(test)]
mod tests;
