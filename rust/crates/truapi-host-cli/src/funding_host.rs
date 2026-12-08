//! The CLI signing host's funding surface: the overlay, provider screens,
//! provider workers and the user's `/funding` commands. The README's
//! "Funding" section walks through the flow and the variables it reads:
//! `TRUAPI_FUNDING_PROVIDER_NAMES`, `TRUAPI_FUNDING_WORKERS`,
//! `TRUAPI_FUNDING_SELECT`, `TRUAPI_FUNDING_LEDGER` and `TRUAPI_FUNDING_LOG`.

use std::{
	collections::{BTreeMap, HashMap, HashSet},
	fs::OpenOptions,
	io::Write,
	path::PathBuf,
	sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak},
	time::Duration,
};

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
		FundingPlatform, FundingPresentOutcome, FundingPresentation, FundingQuoteList,
		FundingQuoteRow, FundingQuoteState, PaymentPlatform, ProductContext, ProductId,
		ProductStorage, ProductStorageKey, TopUpPlatform,
	},
};

use crate::{
	network::Stack,
	platform::{ApprovalPolicy, CliPlatform},
	published_worker::PublishedWorkers,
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

/// Where a provider's App screen is opened.
const APP_GATEWAY: &str = "https://dot.li";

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
/// unless `TRUAPI_FUNDING_WORKERS` gives a local script in its place.
fn worker_sources(network: &Stack, user: &CliPlatform) -> HashMap<ProductId, WorkerSource> {
	let (offered, _invalid) = provider_config(&provider_names(), network.tld());
	let offered: Vec<ProductId> = offered.into_iter().map(|entry| entry.product_id).collect();
	let mut sources = HashMap::new();
	match PublishedWorkers::new(network, user.chains()).zip(user.state_dir()) {
		Some((workers, state_dir)) => {
			let published = WorkerSource::Published {
				workers: Arc::new(workers),
				cache: state_dir.join("published-workers"),
			};
			for provider in &offered {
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
		let sources = worker_sources(network, &user);
		let transcript = transcript();
		let offers_providers = !sources.is_empty();
		let workers = CliWorkerHost::install(runtime, sources, ui, transcript.clone())?;
		let host = Arc::new(Self {
			user,
			transcript,
			runtime: Arc::downgrade(runtime),
			asked: Mutex::default(),
			quotes_pushed: watch::Sender::new(0),
			options_changed: watch::Sender::new(0),
			offers_providers,
		});
		runtime.set_funding_feed(host.clone());
		runtime.set_funding_platform(host);
		if let Some(ledger) = std::env::var_os("TRUAPI_FUNDING_LEDGER").map(PathBuf::from) {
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
	) -> Option<(FundingRail, FundingOptions)> {
		if !self.offers_providers {
			return select_route(runtime, intent);
		}
		wait_for_route(
			|| select_route(runtime, intent),
			|| runtime.funding_providers_read(),
			self.options_changed.subscribe(),
		)
		.await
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

/// Select a route in session `intent`'s overlay, and answer the options it
/// leads to: the crypto `network` and `token` `TRUAPI_FUNDING_SELECT` names
/// (`<network>:<token>`), or else the defaults, the core's first rail and,
/// for crypto, its first token and then its first network. The core answers
/// a selection before `select_funding_options` returns.
fn select_route(
	runtime: &HostRuntime<SigningHost>,
	intent: &str,
) -> Option<(FundingRail, FundingOptions)> {
	let picked = std::env::var("TRUAPI_FUNDING_SELECT").ok();
	let picked = picked.as_deref().and_then(|route| route.split_once(':'));
	let offered = runtime.funding_options(intent)?;
	let rail = match picked {
		Some(_) => FundingRail::Crypto,
		None => offered.rails.first().copied().unwrap_or(FundingRail::Card),
	};
	let asset = match (rail, picked) {
		(FundingRail::Crypto, Some((_, token))) => Some(token.to_string()),
		(FundingRail::Crypto, None) => offered.tokens.first().cloned(),
		(FundingRail::Card | FundingRail::Bank, _) => None,
	};
	let select = |network: Option<String>| {
		let selection =
			FundingSelection { rail, asset: asset.clone(), network, country: None, currency: None };
		runtime.select_funding_options(intent, selection);
		runtime.funding_options(intent)
	};
	let options = select(None)?;
	let network = match (rail, picked) {
		(FundingRail::Crypto, Some((network, _))) => Some(network.to_string()),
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

/// The provider screens waiting on the user, by session intent.
static FRAMES: Mutex<BTreeMap<String, oneshot::Sender<FundingFrameOutcome>>> =
	Mutex::new(BTreeMap::new());

fn answer_frame(intent: &str, outcome: FundingFrameOutcome) -> bool {
	let answer = FRAMES.lock().unwrap_or_else(PoisonError::into_inner).remove(intent);
	answer.is_some_and(|answer| answer.send(outcome).is_ok())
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

	/// Take the default route, ask its providers for quotes, and put each
	/// quote to the user until they pick one.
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
		let selected = self.served_route(&runtime, &session.intent).await;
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

	/// Print a link to the provider's screen: its App on dotNS at the route,
	/// or the page itself. It stays open until the provider closes it or the
	/// user types `/funding close`. Under `--auto-accept` it finishes at once,
	/// a page at its return URL.
	async fn present_provider_frame(
		&self,
		provider: &ProductContext,
		intent: String,
		target: FundingFrameTarget,
	) -> Result<FundingFrameOutcome, GenericError> {
		let (link, finished) = match target {
			FundingFrameTarget::App { route } => (
				format!("{APP_GATEWAY}/{}{route}", provider.product_id),
				FundingFrameOutcome::Closed,
			),
			FundingFrameTarget::Page { url, return_url } => (
				url,
				return_url.map_or(FundingFrameOutcome::Closed, |url| {
					FundingFrameOutcome::Returned { url }
				}),
			),
		};
		crate::terminal_ui::output_success(
			format!("{} asks you to open a screen for {intent}", provider.product_id),
			Some(format!("{link}\nWhen you are done, type /funding close {intent}")),
		);
		self.transcript.record(serde_json::json!({
			"kind": "frame",
			"intent": intent,
			"provider": provider.product_id.as_str(),
			"link": link,
		}));
		let outcome = if self.user.approval_policy() == ApprovalPolicy::AutoAccept {
			finished
		} else {
			let (answer, answered) = oneshot::channel();
			FRAMES
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.insert(intent.clone(), answer);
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
		OpenOptions::new()
			.create(true)
			.append(true)
			.open(&self.ledger)
			.and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
			.map(|()| true)
			.map_err(|error| format!("funding ledger could not be appended to: {error}"))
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
