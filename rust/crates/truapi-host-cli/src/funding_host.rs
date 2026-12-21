//! The CLI signing host's funding surface: the overlay, provider screens,
//! provider workers and the user's `/funds` commands. The README's
//! "Funding" section walks through the flow and the variables it reads:
//! `TRUAPI_FUNDING_PROVIDER_NAMES`, `TRUAPI_FUNDING_WORKERS`,
//! `TRUAPI_FUNDING_SELECT`, `TRUAPI_FUNDING_LEDGER` and `TRUAPI_FUNDING_LOG`.

use std::{
	collections::{BTreeMap, HashMap, HashSet},
	fs::OpenOptions,
	io::Write,
	path::{Path, PathBuf},
	sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
	time::Duration,
};

use anyhow::Context as _;
use futures::{
	channel::oneshot,
	stream::{self, BoxStream, StreamExt},
};
use tokio::sync::watch;
use truapi::{
	FundingFeed, HostRuntime, SigningHost,
	host_logic::{
		funding::{CancelTerms, FundingCancel},
		funding_providers::{
			FUNDING_MIN_AMOUNT, FundingOptions, FundingSelection, provider_config,
		},
	},
	latest::{
		FundingDirection, FundingFrameOutcome, FundingFrameTarget, FundingRail, GenericError,
		HostFundingStatusSubscribeItem, HostPaymentError, HostPaymentRequest,
		HostPaymentStatusSubscribeError, HostPaymentStatusSubscribeItem, HostPaymentTopUpError,
		HostPaymentTopUpRequest, HostPaymentTopUpStatusSubscribeError,
		HostPaymentTopUpStatusSubscribeItem,
	},
	platform::{
		ExecutableKind, FundingPlatform, FundingPresentOutcome, FundingPresentation,
		FundingQuoteList, FundingQuoteRow, FundingQuoteState, PaymentPlatform, ProductContext,
		ProductId, ProductStorage, ProductStorageKey, TopUpPlatform,
	},
};

use crate::{
	bootstrap, contacts, frame_server,
	network::Stack,
	platform::{ApprovalPolicy, CliPlatform},
	published_worker::PublishedWorkers,
	signing_shell::{CASH_DECIMALS, FundingRoute},
	terminal_ui::UiHandle,
	transcript::Transcript,
	worker_host::{CliWorkerHost, WorkerSource},
};

/// How long an overlay waits for the core to read the offered providers'
/// manifests from dotNS.
const PROVIDER_READ_WAIT: Duration = Duration::from_secs(30);

/// How often an overlay waiting on the providers checks whether dotNS has
/// answered for each, as an answer that changes nothing is not announced.
const PROVIDER_READ_POLL: Duration = Duration::from_millis(250);

/// Offer the providers `TRUAPI_FUNDING_PROVIDER_NAMES` names, as an app offers
/// those its remote configuration lists.
pub fn offer_providers(runtime: &HostRuntime<SigningHost>) {
	let names = provider_names();
	if !names.is_empty() {
		runtime.set_funding_provider_config(names);
	}
}

/// The names `TRUAPI_FUNDING_PROVIDER_NAMES` lists, comma-separated.
fn provider_names() -> Vec<String> {
	comma_separated("TRUAPI_FUNDING_PROVIDER_NAMES")
}

fn comma_separated(variable: &str) -> Vec<String> {
	std::env::var(variable)
		.unwrap_or_default()
		.split(',')
		.map(str::trim)
		.filter(|entry| !entry.is_empty())
		.map(str::to_string)
		.collect()
}

/// The funding transcript, shared by every runtime the process builds, so a
/// session provisioned after startup appends to it rather than truncating it.
fn transcript() -> Arc<Transcript> {
	static TRANSCRIPT: OnceLock<Arc<Transcript>> = OnceLock::new();
	TRANSCRIPT
		.get_or_init(|| Arc::new(Transcript::from_env("TRUAPI_FUNDING_LOG", "funding")))
		.clone()
}

/// Where each offered provider's worker comes from: the bundle it publishes,
/// read through `published` and kept under the state directory it comes
/// with, unless `TRUAPI_FUNDING_WORKERS` gives a local script in its place.
fn worker_sources(
	published: Option<&(Arc<PublishedWorkers>, PathBuf)>,
	offered: &[ProductId],
) -> HashMap<ProductId, WorkerSource> {
	let mut sources = HashMap::new();
	match published {
		Some((workers, state_dir)) => {
			let published = WorkerSource::Published {
				workers: workers.clone(),
				cache: state_dir.join("published-workers"),
			};
			for provider in offered {
				sources.insert(provider.clone(), published.clone());
			}
		},
		None if !offered.is_empty() => tracing::warn!(
			"published funding providers get no worker: the stack names no dotNS registry or \
			 IPFS gateway, or the host keeps no state"
		),
		None => {},
	}
	for entry in comma_separated("TRUAPI_FUNDING_WORKERS") {
		let Some((provider, script)) = entry.split_once('=') else {
			tracing::warn!(%entry, "skipping a funding worker without `=<script>`");
			continue;
		};
		match provider.trim().parse::<ProductId>() {
			Ok(provider) if offered.contains(&provider) => {
				sources.insert(provider, WorkerSource::Script(PathBuf::from(script.trim())));
			},
			_ => tracing::warn!(%entry, "skipping a funding worker for a provider not offered"),
		}
	}
	sources
}

/// The funding overlay and provider screens of the CLI signing host.
pub struct CliFundingHost {
	/// Where the user's answers come from.
	user: Arc<CliPlatform>,
	transcript: Arc<Transcript>,
	runtime: Weak<HostRuntime<SigningHost>>,
	/// Sessions whose current cancel offer the user was asked about.
	asked: Mutex<HashSet<String>>,
	/// Bumped on every quote list the core pushes.
	quotes_pushed: watch::Sender<u64>,
	/// Bumped every time the core says an overlay's options changed.
	options_changed: watch::Sender<u64>,
	/// Whether any provider is offered, so an overlay with none yet waits for
	/// the core to read their manifests.
	offers_providers: bool,
	/// Where each offered provider's App opens on the stack's `web-gateway`.
	/// Empty when the stack names none.
	app_urls: HashMap<ProductId, String>,
	/// Serves the providers' Apps to the user's browser. `None` when the
	/// stack has nowhere to read them from or the host keeps no state.
	screens: Option<ProviderScreens>,
}

/// The offered providers' published Apps, each served on a loopback port of
/// its own as the provider's App on this host, so a screen opened there
/// shares the storage its worker reads.
struct ProviderScreens {
	apps: Arc<PublishedWorkers>,
	/// Where fetched Apps are kept.
	cache: PathBuf,
	/// Stops the servers when the runtime they hold is replaced.
	workers: Arc<CliWorkerHost>,
	/// The address each provider's App is served at, once it is.
	served: tokio::sync::Mutex<HashMap<ProductId, String>>,
}

impl ProviderScreens {
	/// The address `provider`'s App is served at on `runtime`, fetching and
	/// serving it first unless it already is.
	async fn address(
		&self,
		runtime: Arc<HostRuntime<SigningHost>>,
		provider: &ProductId,
	) -> anyhow::Result<String> {
		let mut served = self.served.lock().await;
		if let Some(address) = served.get(provider) {
			return Ok(address.clone());
		}
		// A page without the bridge script cannot reach the host.
		bootstrap::read_container(&bootstrap::container_path())?;
		let site = self.apps.unpack_app(provider, &self.cache).await?;
		let product = frame_server::ProductSelection::new(
			provider.clone(),
			ExecutableKind::App,
			runtime.stack(),
		)?;
		let frames = frame_server::bind(Some(([127, 0, 0, 1], 0).into())).await?.serving(site);
		let address = frames.endpoint().replacen("ws://", "http://", 1);
		let provider_id = provider.clone();
		let server = tokio::spawn(async move {
			if let Err(error) = frame_server::accept_loop(runtime, product, frames).await {
				tracing::warn!(provider = %provider_id, %error, "serving a provider's screens stopped");
			}
		});
		self.workers.hold(server.abort_handle());
		served.insert(provider.clone(), address.clone());
		Ok(address)
	}
}

impl CliFundingHost {
	/// Serve funding on `runtime`, asking `user`. Worker output goes to `ui`
	/// when the host runs one. Answers the host running the providers'
	/// workers, to shut down when `runtime` is replaced.
	pub fn install(
		runtime: &Arc<HostRuntime<SigningHost>>,
		network: &Stack,
		user: Arc<CliPlatform>,
		ui: Option<UiHandle>,
	) -> anyhow::Result<Arc<CliWorkerHost>> {
		let (offered, _invalid) = provider_config(&provider_names(), network.tld());
		let offered: Vec<ProductId> = offered.into_iter().map(|entry| entry.product_id).collect();
		let published = PublishedWorkers::new(network, user.chains())
			.zip(user.state_dir())
			.map(|(workers, state_dir)| (Arc::new(workers), state_dir));
		let sources = worker_sources(published.as_ref(), &offered);
		let app_urls = offered
			.into_iter()
			.filter_map(|provider| {
				let url = network.web_url(provider.as_str())?;
				Some((provider, url))
			})
			.collect();
		let transcript = transcript();
		let offers_providers = !sources.is_empty();
		let workers = CliWorkerHost::install(runtime, sources, ui, transcript.clone())?;
		let screens = published.map(|(apps, state_dir)| ProviderScreens {
			apps,
			cache: state_dir.join("published-apps"),
			workers: workers.clone(),
			served: tokio::sync::Mutex::default(),
		});
		let host = Arc::new(Self {
			user,
			transcript,
			runtime: Arc::downgrade(runtime),
			asked: Mutex::default(),
			quotes_pushed: watch::Sender::new(0),
			options_changed: watch::Sender::new(0),
			offers_providers,
			app_urls,
			screens,
		});
		runtime.set_funding_feed(host.clone());
		runtime.set_funding_platform(host);
		if let Some(ledger) = ledger_path() {
			let payments = Arc::new(CliPaymentHost { ledger });
			runtime.set_top_up_platform(payments.clone());
			runtime.set_payment_platform(payments);
		}
		Ok(workers)
	}

	fn asked(&self) -> MutexGuard<'_, HashSet<String>> {
		self.asked.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Put the provider's cancel offer on session `intent` to the user, once
	/// per offer, and pass on their answer.
	fn ask_about_offer(&self, runtime: Arc<HostRuntime<SigningHost>>, intent: String) {
		let offer = match runtime.funding_session(&intent).and_then(|session| session.cancel) {
			Some(FundingCancel::Offered { fee, refund, .. }) => CancelTerms { fee, refund },
			_ => {
				self.asked().remove(&intent);
				return;
			},
		};
		if !self.asked().insert(intent.clone()) {
			return;
		}
		let user = self.user.clone();
		let transcript = self.transcript.clone();
		tokio::spawn(async move {
			let detail =
				format!("{intent}: the provider keeps {} and returns {}", offer.fee, offer.refund);
			let accepted = user.decide("accept the provider's cancel offer", detail).await;
			match runtime.confirm_funding_cancel(&intent, accepted.then_some(offer)).await {
				Ok(answer) => transcript.record(serde_json::json!({
					"kind": "cancel-confirm",
					"intent": intent,
					"answer": format!("{answer:?}"),
				})),
				Err(error) => {
					tracing::warn!(%intent, reason = %error.reason, "answering a cancel offer failed")
				},
			}
		});
	}

	/// [`select_route`] in session `intent`'s overlay, once a provider serves
	/// it or none will, as the core offers a provider only once it has read
	/// its manifest; see [`wait_for_route`].
	async fn served_route(
		&self,
		runtime: &HostRuntime<SigningHost>,
		intent: &str,
		route: Option<&FundingRoute>,
	) -> Option<(FundingRail, FundingOptions)> {
		if !self.offers_providers {
			return select_route(runtime, intent, route);
		}
		wait_for_route(
			|| select_route(runtime, intent, route),
			|| runtime.funding_providers_read(),
			self.options_changed.subscribe(),
		)
		.await
	}

	/// The loopback address `provider`'s App is served at by this host.
	async fn served_screen(&self, provider: &ProductId) -> anyhow::Result<String> {
		let screens = self.screens.as_ref().context(
			"the stack names no dotNS registry or IPFS gateway, or the host keeps no state",
		)?;
		let runtime = self.runtime.upgrade().context("the signing host is gone")?;
		screens.address(runtime, provider).await
	}

	/// Ask for session `intent`'s quotes of `amount`, and wait until every
	/// provider has answered. Empty when the selection cannot be quoted.
	async fn answered_quotes(
		&self,
		runtime: &HostRuntime<SigningHost>,
		intent: &str,
		amount: u128,
	) -> Vec<FundingQuoteRow> {
		let mut pushed = self.quotes_pushed.subscribe();
		let Some(request_id) = runtime.request_funding_quotes(intent, amount) else {
			return Vec::new();
		};
		loop {
			let rows = runtime
				.funding_quotes(intent)
				.filter(|list| list.request_id == request_id)
				.map(|list| list.rows);
			if let Some(rows) = rows &&
				!rows.iter().any(|row| matches!(row.state, FundingQuoteState::Pending))
			{
				return rows;
			}
			// The sender lives as long as `self`.
			if pushed.changed().await.is_err() {
				return Vec::new();
			}
		}
	}
}

/// The route of the host's own ask, from the `/funds` command that names it
/// to the overlay it opens. The shell runs one command at a time, so one is
/// enough.
static HOST_ROUTE: Mutex<Option<FundingRoute>> = Mutex::new(None);

fn host_route() -> MutexGuard<'static, Option<FundingRoute>> {
	HOST_ROUTE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The route of a product's ask: the crypto network and token
/// `TRUAPI_FUNDING_SELECT` names (`<network>:<token>`), if any.
fn product_route() -> Option<FundingRoute> {
	let picked = std::env::var("TRUAPI_FUNDING_SELECT").ok()?;
	let (network, token) = picked.split_once(':')?;
	Some(FundingRoute::Crypto(Some((network.to_string(), token.to_string()))))
}

/// Select `route` in session `intent`'s overlay, and answer the options it
/// leads to. What it leaves open takes the defaults: the core's first rail
/// and, for crypto, its first token and then its first network. The core
/// answers a selection before `select_funding_options` returns.
fn select_route(
	runtime: &HostRuntime<SigningHost>,
	intent: &str,
	route: Option<&FundingRoute>,
) -> Option<(FundingRail, FundingOptions)> {
	let offered = runtime.funding_options(intent)?;
	let (rail, picked, country) = match route {
		Some(FundingRoute::Crypto(picked)) => (FundingRail::Crypto, picked.as_ref(), None),
		Some(FundingRoute::Card(country)) => (FundingRail::Card, None, country.clone()),
		Some(FundingRoute::Bank(country)) => (FundingRail::Bank, None, country.clone()),
		None => (offered.rails.first().copied().unwrap_or(FundingRail::Card), None, None),
	};
	let asset = match (rail, picked) {
		(FundingRail::Crypto, Some((_, token))) => Some(token.clone()),
		(FundingRail::Crypto, None) => offered.tokens.first().cloned(),
		(FundingRail::Card | FundingRail::Bank, _) => None,
	};
	let select = |network: Option<String>| {
		let selection = FundingSelection {
			rail,
			asset: asset.clone(),
			network,
			country: country.clone(),
			currency: None,
		};
		runtime.select_funding_options(intent, selection);
		runtime.funding_options(intent)
	};
	let options = select(None)?;
	let network = match (rail, picked) {
		(FundingRail::Crypto, Some((network, _))) => Some(network.clone()),
		(FundingRail::Crypto, None) => {
			options.networks.first().map(|network| network.network.clone())
		},
		(FundingRail::Card | FundingRail::Bank, _) => None,
	};
	match network {
		Some(network) => select(Some(network)).map(|options| (rail, options)),
		None => Some((rail, options)),
	}
}

/// The route `select` answers, once a provider serves it, once `read` says
/// dotNS has answered for every provider and none does, or after
/// [`PROVIDER_READ_WAIT`]. Selected again whenever `changed` says the
/// options changed, and every [`PROVIDER_READ_POLL`].
async fn wait_for_route(
	mut select: impl FnMut() -> Option<(FundingRail, FundingOptions)>,
	read: impl Fn() -> bool,
	mut changed: watch::Receiver<u64>,
) -> Option<(FundingRail, FundingOptions)> {
	let deadline = tokio::time::Instant::now() + PROVIDER_READ_WAIT;
	loop {
		// Asked before selecting, so a provider read in between still shows
		// in the selection.
		let all_read = read();
		let selected = select();
		// Selecting sends the options again; only a later change is news.
		changed.borrow_and_update();
		let served = selected.as_ref().is_some_and(|(_, options)| !options.candidates.is_empty());
		if served || all_read || tokio::time::Instant::now() >= deadline {
			return selected;
		}
		let poll = (tokio::time::Instant::now() + PROVIDER_READ_POLL).min(deadline);
		tokio::select! {
			Ok(()) = changed.changed() => {},
			() = tokio::time::sleep_until(poll) => {},
		}
	}
}

/// The amount the overlay asks quotes for: the product's, or else the
/// smallest the selection takes. `None` when a crypto selection has no
/// network to ask on.
fn quote_amount(
	rail: FundingRail,
	options: &FundingOptions,
	session: &FundingPresentation,
) -> Option<u128> {
	if rail == FundingRail::Crypto && options.networks.is_empty() {
		return None;
	}
	Some(session.amount.or(options.limits.min).unwrap_or(FUNDING_MIN_AMOUNT))
}

/// A provider screen waiting on the user.
struct OpenFrame {
	/// What the user opens to see it.
	link: String,
	/// Why this host does not serve the screen, when it does not.
	unserved: Option<String>,
	answer: oneshot::Sender<FundingFrameOutcome>,
}

/// The provider screens waiting on the user, by session intent.
static FRAMES: Mutex<BTreeMap<String, OpenFrame>> = Mutex::new(BTreeMap::new());

fn frames() -> MutexGuard<'static, BTreeMap<String, OpenFrame>> {
	FRAMES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn answer_frame(intent: &str, outcome: FundingFrameOutcome) -> bool {
	let frame = frames().remove(intent);
	frame.is_some_and(|frame| frame.answer.send(outcome).is_ok())
}

/// Where `provider`'s App opens at `route`: under `app_url`, its address on
/// the stack's `web-gateway`, or else by its dotNS name, which a host opens.
fn app_link(app_url: Option<&String>, provider: &ProductId, route: &str) -> String {
	match app_url {
		Some(app_url) => format!("{}{route}", app_url.trim_end_matches('/')),
		None => format!("{provider}{route}"),
	}
}

/// Where the user finds session `intent`'s provider screen, and how they say
/// they are done with it. `unserved` is why the screen is not served by this
/// host, when it is not: what the user does on it then never reaches the
/// session.
fn frame_prompt(link: &str, intent: &str, unserved: Option<&str>) -> String {
	let unserved = unserved.map_or_default(|reason| {
		format!(
			"\nThis host could not serve the screen ({reason}), so the page cannot act on the \
			 session. Use /funds write in its place."
		)
	});
	format!("{link}{unserved}\nWhen you are done, type /funds close {intent}")
}

/// A CASH amount in units as dollars, with at least two decimals.
fn cash(units: u128) -> String {
	let scale = 10u128.pow(CASH_DECIMALS as u32);
	let fraction = format!("{:0width$}", units % scale, width = CASH_DECIMALS);
	format!("${}.{:0<2}", units / scale, fraction.trim_end_matches('0'))
}

/// Open a funding session for `amount` on the host's own behalf over
/// `route`, as an app's Balance card does. Returns once the user started it
/// with a provider or turned every quote down.
pub async fn open(
	runtime: &HostRuntime<SigningHost>,
	direction: FundingDirection,
	route: FundingRoute,
	amount: u128,
) -> Result<String, String> {
	*host_route() = Some(route);
	let opened = runtime.open_funding(direction, Some(amount)).await;
	// An ask refused before its overlay opened did not take the route.
	host_route().take();
	Ok(match opened.map_err(|error| error.reason)? {
		Some(intent) => {
			format!("Funding session {intent} started; /funds resume {intent} shows where it is")
		},
		None => "No funding session started: no provider quoted, or you declined every quote"
			.to_string(),
	})
}

/// Where session `intent` stands, with the cancel offer and the provider
/// screen waiting on the user, or how it ended. A screen the provider asked
/// for that is not open yet is opened, and prints its own link.
pub fn resume(runtime: &HostRuntime<SigningHost>, intent: &str) -> Result<String, String> {
	let session = runtime.funding_session(intent);
	let status = match &session {
		Some(session) => format!("{:?}", session.status(truapi::current_unix_millis())),
		None => {
			let summary = runtime
				.funding_summary(intent)
				.ok_or_else(|| format!("no funding session {intent}"))?;
			format!("{:?}", summary.status)
		},
	};
	transcript().record(serde_json::json!({
		"kind": "resumed",
		"intent": intent,
		"status": status,
	}));
	let Some(session) = session else {
		return Ok(format!("{intent} ended: {status}"));
	};
	let direction = match session.direction {
		FundingDirection::In => "add",
		FundingDirection::Out => "send",
	};
	let amount = session.amount.map_or_else(|| "an amount to choose".to_string(), cash);
	let provider = session.provider_id.as_ref().map_or("no provider yet", ProductId::as_str);
	let mut lines = vec![format!("{intent}: {direction} {amount} with {provider}, {status}")];
	if let Some(FundingCancel::Offered { fee, refund, .. }) = &session.cancel {
		lines.push(format!(
			"The provider offers to cancel: it keeps {} and returns {}",
			cash(*fee),
			cash(*refund),
		));
	}
	let open = frames()
		.get(intent)
		.map(|frame| frame_prompt(&frame.link, intent, frame.unserved.as_deref()));
	match open {
		Some(prompt) => lines.push(prompt),
		None => {
			runtime.open_provider_frame(intent);
		},
	}
	Ok(lines.join("\n"))
}

/// Pay `amount` from the balance to a contact once the user approves: the
/// one called `name`, or else the one the contact picker offers. The payment
/// completes in the ledger `TRUAPI_FUNDING_LEDGER` names, as a product's
/// does; a host without one has no payment engine.
pub async fn send_to_contact(
	user: &CliPlatform,
	name: Option<&str>,
	amount: u128,
) -> Result<String, String> {
	let (contact, account) = contacts::payee(name).ok_or_else(|| match name {
		Some(name) => format!("no contact called {name}"),
		None => "no contact to pay".to_string(),
	})?;
	let ledger = ledger_path().ok_or_else(|| {
		"this host has no payment engine: set TRUAPI_FUNDING_LEDGER (test networks only)"
			.to_string()
	})?;
	let destination = format!("0x{}", hex::encode(account));
	let detail = format!("{} to {contact} ({destination})", cash(amount));
	if !user.decide("send to a contact", detail.clone()).await {
		return Ok(format!("Not sent: {detail}"));
	}
	let payment = serde_json::json!({
		"kind": "contact_payment",
		"contact": contact,
		"destination": destination,
		"amount": amount.to_string(),
	});
	append_to_ledger(&ledger, &payment)?;
	transcript().record(payment);
	Ok(format!("Sent {detail}, completed in the ledger"))
}

/// Close session `intent`'s open provider screen as the user. Returns
/// whether one was open.
pub fn close_frame(intent: &str) -> bool {
	answer_frame(intent, FundingFrameOutcome::Dismissed)
}

/// Each session the core holds, with where it stands now.
pub fn sessions(runtime: &HostRuntime<SigningHost>) -> Vec<String> {
	let now = truapi::current_unix_millis();
	runtime
		.funding_entries()
		.into_iter()
		.map(|entry| format!("{} {:?}", entry.session.intent, entry.session.status(now)))
		.collect()
}

/// The id of the session a `/funds` command acts on: the one `named`, by its
/// id or by any part of it no other session the core holds shares, or else
/// the only open one.
pub fn session_id(
	runtime: &HostRuntime<SigningHost>,
	named: Option<&str>,
) -> Result<String, String> {
	let entries = runtime.funding_entries();
	let ids = |open_only: bool| -> Vec<&str> {
		entries
			.iter()
			.filter(|entry| !open_only || !entry.session.is_terminal())
			.map(|entry| entry.session.intent.as_str())
			.collect()
	};
	pick_session(&ids(false), &ids(true), named)
}

/// [`session_id`] among the ids of the sessions `held` and of those `open`.
fn pick_session(held: &[&str], open: &[&str], named: Option<&str>) -> Result<String, String> {
	let Some(named) = named else {
		return match open {
			[id] => Ok(id.to_string()),
			[] => Err("no funding session is open".to_string()),
			several => Err(format!("name one of the open sessions: {}", several.join(", "))),
		};
	};
	if held.contains(&named) {
		return Ok(named.to_string());
	}
	let matching: Vec<&str> = held.iter().copied().filter(|id| id.contains(named)).collect();
	match matching.as_slice() {
		[id] => Ok(id.to_string()),
		// Not one the core holds in full: the command answers for it, as
		// `resume` does for a session that ended.
		[] => Ok(named.to_string()),
		several => Err(format!("{named} is part of several ids: {}", several.join(", "))),
	}
}

/// Cancel session `intent` as the user, and record what that did.
pub async fn cancel(runtime: &HostRuntime<SigningHost>, intent: &str) -> Result<String, String> {
	let outcome = runtime.cancel_funding(intent).await.map_err(|error| error.reason)?;
	let outcome = format!("{outcome:?}");
	transcript().record(serde_json::json!({
		"kind": "cancel",
		"intent": intent,
		"outcome": outcome,
	}));
	Ok(format!("Cancel of {intent}: {outcome}"))
}

/// Write `value` under `key` of the storage of the provider serving session
/// `intent`, as the provider's own screen would. Its worker hears it through
/// `localStorage.subscribe`.
pub async fn write_provider_storage(
	runtime: &HostRuntime<SigningHost>,
	storage: &dyn ProductStorage,
	intent: &str,
	key: String,
	value: String,
) -> Result<String, String> {
	let provider = runtime
		.funding_session(intent)
		.ok_or_else(|| format!("no funding session {intent}"))?
		.provider_id
		.ok_or_else(|| format!("no provider serves {intent} yet"))?;
	storage
		.write(ProductStorageKey::new(provider.clone(), key.clone()).encode(), value.into_bytes())
		.await
		.map_err(|error| format!("{error:?}"))?;
	transcript().record(serde_json::json!({
		"kind": "provider_storage",
		"intent": intent,
		"provider": provider.as_str(),
		"key": key,
	}));
	Ok(format!("Wrote {key} for {intent} to {provider}'s storage"))
}

#[async_trait::async_trait]
impl FundingPlatform for CliFundingHost {
	/// Record the status the product is told, with the core's own status,
	/// which shows what the product's item does not, such as a refund.
	fn funding_session_changed(&self, intent: String, status: HostFundingStatusSubscribeItem) {
		let (tag, amount) = match status {
			HostFundingStatusSubscribeItem::InProgress { .. } => ("InProgress", None),
			HostFundingStatusSubscribeItem::Delivered { credited } => ("Delivered", Some(credited)),
			HostFundingStatusSubscribeItem::Released { debited } => ("Released", Some(debited)),
			HostFundingStatusSubscribeItem::Failed { .. } => ("Failed", None),
		};
		let progress = self
			.runtime
			.upgrade()
			.and_then(|runtime| runtime.funding_session(&intent))
			.map(|session| format!("{:?}", session.status(truapi::current_unix_millis())));
		self.transcript.record(serde_json::json!({
			"kind": "status",
			"intent": intent,
			"tag": tag,
			"amount": amount.map(|amount| amount.to_string()),
			"progress": progress,
		}));
	}

	fn funding_quotes_changed(&self, _intent: String, _quotes: Option<FundingQuoteList>) {
		self.quotes_pushed.send_modify(|pushed| *pushed = pushed.wrapping_add(1));
	}

	/// Select the ask's route, ask its providers for quotes, and put each
	/// quote to the user until they pick one. The host's own ask goes over
	/// the route its `/funds` command named, a product's over
	/// [`product_route`].
	async fn present_funding(
		&self,
		product: Option<&ProductContext>,
		session: FundingPresentation,
	) -> Result<FundingPresentOutcome, GenericError> {
		let Some(runtime) = self.runtime.upgrade() else {
			return Ok(FundingPresentOutcome::Dismissed);
		};
		let direction = match session.direction {
			FundingDirection::In => "In",
			FundingDirection::Out => "Out",
		};
		let amount = session.amount.map(|amount| amount.to_string());
		let asker = product.map_or("the host", |product| product.product_id.as_str());
		let route = match product {
			Some(_) => product_route(),
			None => host_route().take(),
		};
		let selected = self.served_route(&runtime, &session.intent, route.as_ref()).await;
		let providers: Vec<ProductId> = selected
			.iter()
			.flat_map(|(_, options)| &options.candidates)
			.map(|candidate| candidate.provider_id.clone())
			.collect();
		let rows = match selected.and_then(|(rail, options)| quote_amount(rail, &options, &session))
		{
			Some(amount) => self.answered_quotes(&runtime, &session.intent, amount).await,
			None => Vec::new(),
		};
		let mut chosen = None;
		for row in &rows {
			let FundingQuoteState::Quoted { quote } = &row.state else {
				continue;
			};
			let detail = format!(
				"{asker} asks to move {} {direction}: {} quotes {} sent for {} received, fees {}",
				amount.as_deref().unwrap_or("an amount you choose"),
				row.provider_id,
				quote.send_amount,
				quote.receive_amount,
				quote.provider_fee + quote.network_fee,
			);
			if self.user.decide("fund with a provider", detail).await {
				chosen = Some((row.provider_id.clone(), quote.quote_id.clone()));
				break;
			}
		}
		self.transcript.record(serde_json::json!({
			"kind": "presented",
			"intent": session.intent,
			"direction": direction,
			"amount": amount,
			"product": product.map(|product| product.product_id.as_str()),
			"providers": providers,
			"quotes": rows.iter().map(|row| serde_json::json!({
				"provider": row.provider_id,
				"state": match &row.state {
					FundingQuoteState::Pending => "Pending".to_string(),
					FundingQuoteState::Quoted { quote } => format!("Quoted:{}", quote.quote_id),
					FundingQuoteState::Unavailable { reason } => format!("Unavailable:{reason:?}"),
				},
			})).collect::<Vec<_>>(),
			"provider": chosen.as_ref().map(|(provider, _)| provider),
			"outcome": if chosen.is_some() { "Started" } else { "Dismissed" },
		}));
		let Some((provider, quote_id)) = chosen else {
			return Ok(FundingPresentOutcome::Dismissed);
		};
		runtime.select_funding_provider(&session.intent, &provider, &quote_id).await?;
		Ok(FundingPresentOutcome::Started)
	}

	/// Print a link to the provider's screen: its App at the route on the
	/// stack's `web-gateway`, or the page itself. It stays open until the provider closes it or the
	/// user types `/funds close`. Under `--auto-accept` it finishes at once,
	/// a page at its return URL.
	async fn present_provider_frame(
		&self,
		provider: &ProductContext,
		intent: String,
		target: FundingFrameTarget,
	) -> Result<FundingFrameOutcome, GenericError> {
		let auto_accept = self.user.approval_policy() == ApprovalPolicy::AutoAccept;
		let (link, unserved, finished) = match target {
			FundingFrameTarget::App { route } => {
				let named =
					app_link(self.app_urls.get(&provider.product_id), &provider.product_id, &route);
				// A screen that finishes at once is opened by nobody.
				let (link, unserved) = if auto_accept {
					(named, None)
				} else {
					match self.served_screen(&provider.product_id).await {
						Ok(address) => (format!("{address}{route}"), None),
						Err(error) => (named, Some(format!("{error:#}"))),
					}
				};
				(link, unserved, FundingFrameOutcome::Closed)
			},
			FundingFrameTarget::Page { url, return_url } => (
				url,
				None,
				return_url.map_or(FundingFrameOutcome::Closed, |url| {
					FundingFrameOutcome::Returned { url }
				}),
			),
		};
		crate::terminal_ui::output_success(
			format!("{} asks you to open a screen for {intent}", provider.product_id),
			Some(frame_prompt(&link, &intent, unserved.as_deref())),
		);
		self.transcript.record(serde_json::json!({
			"kind": "frame",
			"intent": intent,
			"provider": provider.product_id.as_str(),
			"link": link,
		}));
		let outcome = if auto_accept {
			finished
		} else {
			let (answer, answered) = oneshot::channel();
			frames().insert(intent.clone(), OpenFrame { link, unserved, answer });
			answered.await.unwrap_or(FundingFrameOutcome::Dismissed)
		};
		self.transcript.record(serde_json::json!({
			"kind": "frame_answered",
			"intent": intent,
			"outcome": format!("{outcome:?}"),
		}));
		Ok(outcome)
	}

	// The terminal user always looks at the session, so a provider's screen
	// opens as soon as it is asked for.
	fn provider_frame_requested(&self, _provider: &ProductContext, intent: String) {
		if let Some(runtime) = self.runtime.upgrade() {
			runtime.open_provider_frame(&intent);
		}
	}

	fn close_provider_frame(&self, _provider: &ProductContext, intent: String) {
		answer_frame(&intent, FundingFrameOutcome::Closed);
	}
}

impl FundingFeed for CliFundingHost {
	/// Put a cancel offer the session now carries to the user.
	fn funding_session_changed(&self, intent: String) {
		if let Some(runtime) = self.runtime.upgrade() {
			self.ask_about_offer(runtime, intent);
		}
	}

	fn funding_in_progress_changed(&self, _in_progress: bool) {}

	fn funding_options_changed(&self, _intent: String) {
		self.options_changed.send_modify(|changed| *changed = changed.wrapping_add(1));
	}
}

/// The ledger file `TRUAPI_FUNDING_LEDGER` names, if any.
fn ledger_path() -> Option<PathBuf> {
	std::env::var_os("TRUAPI_FUNDING_LEDGER").map(PathBuf::from)
}

/// Append `line` to the ledger file `ledger`.
fn append_to_ledger(ledger: &Path, line: &serde_json::Value) -> Result<(), String> {
	OpenOptions::new()
		.create(true)
		.append(true)
		.open(ledger)
		.and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
		.map_err(|error| format!("funding ledger could not be appended to: {error}"))
}

/// Top-up and payment engines over a ledger file: every top-up claims in full
/// and every payment completes, once started. Starts are kept one JSON object
/// per line, so a restarted host still answers for them.
struct CliPaymentHost {
	ledger: PathBuf,
}

impl CliPaymentHost {
	/// Whether `kind` with `id` was started by `product`.
	fn started(&self, kind: &str, product: &ProductContext, id: &[u8; 32]) -> bool {
		let id = hex::encode(id);
		std::fs::read_to_string(&self.ledger)
			.unwrap_or_default()
			.lines()
			.filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
			.any(|line| {
				line["kind"] == kind &&
					line["product"] == product.product_id.as_str() &&
					line["id"] == id.as_str()
			})
	}

	/// Record a start: `Ok(false)` when the id was already used, an error
	/// when the ledger could not be written, as a start it does not keep would
	/// read as unknown after a restart.
	fn start(
		&self,
		kind: &str,
		product: &ProductContext,
		id: &[u8; 32],
		amount: u128,
	) -> Result<bool, String> {
		if self.started(kind, product, id) {
			return Ok(false);
		}
		let line = serde_json::json!({
			"kind": kind,
			"product": product.product_id.as_str(),
			"id": hex::encode(id),
			"amount": amount.to_string(),
		});
		append_to_ledger(&self.ledger, &line).map(|()| true)
	}
}

#[async_trait::async_trait]
impl TopUpPlatform for CliPaymentHost {
	async fn top_up(
		&self,
		product: &ProductContext,
		request: HostPaymentTopUpRequest,
	) -> Result<(), HostPaymentTopUpError> {
		match self.start("top_up", product, &request.id, request.amount) {
			Ok(true) => Ok(()),
			Ok(false) => Err(HostPaymentTopUpError::AlreadyExists),
			Err(reason) => Err(HostPaymentTopUpError::Unknown { reason }),
		}
	}

	fn subscribe_top_up_status(
		&self,
		product: &ProductContext,
		id: [u8; 32],
	) -> BoxStream<
		'static,
		Result<HostPaymentTopUpStatusSubscribeItem, HostPaymentTopUpStatusSubscribeError>,
	> {
		if !self.started("top_up", product, &id) {
			return stream::iter([Err(HostPaymentTopUpStatusSubscribeError::TopUpNotFound)])
				.boxed();
		}
		stream::iter([
			Ok(HostPaymentTopUpStatusSubscribeItem::Detecting),
			Ok(HostPaymentTopUpStatusSubscribeItem::Claiming),
			Ok(HostPaymentTopUpStatusSubscribeItem::Claimed { finalized: true }),
		])
		.boxed()
	}
}

#[async_trait::async_trait]
impl PaymentPlatform for CliPaymentHost {
	async fn request_payment(
		&self,
		product: &ProductContext,
		request: HostPaymentRequest,
	) -> Result<(), HostPaymentError> {
		match self.start("payment", product, &request.id, request.amount) {
			Ok(true) => Ok(()),
			Ok(false) => Err(HostPaymentError::AlreadyExists),
			Err(reason) => Err(HostPaymentError::Unknown { reason }),
		}
	}

	fn subscribe_payment_status(
		&self,
		product: &ProductContext,
		id: [u8; 32],
	) -> BoxStream<'static, Result<HostPaymentStatusSubscribeItem, HostPaymentStatusSubscribeError>>
	{
		if !self.started("payment", product, &id) {
			return stream::iter([Err(HostPaymentStatusSubscribeError::PaymentNotFound)]).boxed();
		}
		stream::iter([
			Ok(HostPaymentStatusSubscribeItem::Processing),
			Ok(HostPaymentStatusSubscribeItem::Completed),
		])
		.boxed()
	}
}

#[cfg(test)]
mod tests;
