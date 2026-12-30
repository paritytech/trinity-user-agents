//! Keeps the stack's descriptor current while the core runs.
//!
//! [`StackRefresh::load`] resolves the stack the core starts on without
//! touching the network. [`StackRefresh::start`] then fetches the descriptor
//! through the host, in the background, whenever the copy is old enough. A
//! host that does not fetch it is still told the stack's status, through
//! [`StackRefresh::start_reporting`].

use core::time::Duration;
use std::sync::{Arc, Mutex, OnceLock};

use futures::{
	FutureExt, StreamExt,
	channel::mpsc,
	future::{Either, pending, select},
};
use trinity_stack::{Descriptor, FetchRequest, Pointer, Served};
use truapi::latest::GenericError;

#[cfg(not(target_arch = "wasm32"))]
use super::StackServices;
use super::{
	PaymentAssetIds, ReservedValuesPolicy, Stack, StackError, StackFetchRequest,
	StackFetchResponse, StackRecords, StackStatus,
	fetcher::{self, StackFetcher},
	records::RecordWrite,
	source::{Listing, StackSource},
};
use crate::{
	BackgroundTask, Spawner,
	chain_runtime::{GenesisCheck, GenesisHashes},
	markers,
	time::{Clock, Timer},
	wake::WakeSignal,
};

/// The largest descriptor the core reads.
const MAX_DESCRIPTOR_BYTES: u32 = 1024 * 1024;

/// How long a record's store has to finish before it counts as failed. A
/// store that never finished would hold the loop, and no later fetch could
/// start.
pub const STORE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the core waits for the stored record, so that a host whose storage
/// never answers cannot keep the runtime from starting. Past this,
/// [`StackRefresh::load`] and [`StackRefresh::import`] go on as if there were
/// none, and a stack a person imported fails to import or open.
const RECORD_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// What a host does for the stack the core runs: fetch its descriptor, and
/// show what the core reports about it. After a failed fetch the core keeps
/// what it holds and tries again later.
pub trait StackHost: StackFetcher {
	/// The stack's status when the refresh starts, and again whenever it
	/// changes. Return promptly: the refresh waits on it.
	fn stack_changed(&self, status: StackStatus);
}

/// The stack a host build runs and the background refresh of its descriptor.
pub struct StackRefresh {
	shared: Arc<Shared>,
	/// The refresh loop, or the loop that only reports, once started.
	task: OnceLock<BackgroundTask>,
	/// Asks the refresh loop for a fetch now. That loop ends once this drops.
	refresh_requests: WakeSignal,
}

struct Shared {
	source: Mutex<StackSource>,
	records: Box<dyn StackRecords>,
	timer: Arc<dyn Timer>,
	clock: Box<dyn Clock>,
	/// Wakes the loop when what a chain answered changed the status.
	chain_answers: WakeSignal,
}

/// Checks the chains of a [`StackRefresh`]'s stack against its descriptor.
///
/// A chain whose genesis hash is not the descriptor's is reported in
/// [`StackStatus::mismatches`], and the refresh fetches the descriptor sooner.
/// A People chain whose `NetworkSuffix` is not the descriptor's `tld` is
/// reported there too, once this runtime has read the suffix.
#[derive(Clone)]
pub struct StackChecks {
	shared: Arc<Shared>,
}

impl StackChecks {
	/// The check a `ChainRuntime` reports each connection's genesis hash to.
	pub fn genesis_check(&self) -> Arc<dyn GenesisCheck> {
		self.shared.clone()
	}

	/// Takes People's `NetworkSuffix.NetworkSuffix` as read from the chain.
	///
	/// A suffix that is not the stack's `tld` is reported in
	/// [`StackStatus::mismatches`] until a later read gives the `tld` or the
	/// refresh drops with its runtime. The suffix is kept in memory only, so
	/// a runtime built again reports none until it reads one.
	pub fn people_suffix_answered(&self, answered: &[u8]) {
		let listing = self.shared.source().people_suffix_answered(answered);
		self.shared.answer_recorded(listing);
	}
}

impl GenesisCheck for Shared {
	fn chain_answered(&self, hashes: GenesisHashes) {
		let listing = self.source().chain_answered(hashes);
		self.answer_recorded(listing);
	}
}

impl StackRefresh {
	/// Resolves the stack a host build runs. `pointer` is the stack's pointer,
	/// which must carry a key when `reserved_values` allows reserved values,
	/// `bundled` the copy the build ships, and `reserved_values` the build's
	/// policy on reserved values. For an unsigned stack the core trusts
	/// whoever serves the descriptor: a fetched copy with a lower `sequence`
	/// replaces the one it holds, and later starts keep it while builds bundle
	/// the same copy or one with a lower `sequence`. The bundled copy, a stored one and
	/// every fetched one are held to the same policy, so a newer copy that
	/// names a reserved value the build does not allow is refused and the core
	/// keeps the copy it holds.
	///
	/// Starts from the copy `records` holds or from `bundled`, as
	/// [`trinity_stack::StackReader::load`] picks, and never waits on the
	/// network. Fails with a [`StackError`] naming the
	/// rule the policy, the pointer or `bundled` breaks, in that order. A record that
	/// cannot be read, or is not read within a few seconds, is logged and
	/// ignored.
	///
	/// The stack keeps the TLD `bundled` names, and one allowed reserved
	/// values keeps the other fields [`ReservedValuesPolicy`] says it pins. A
	/// stored copy that changes one is logged and ignored, and a fetched one
	/// is refused, so the core keeps the copy it holds.
	///
	/// `clock` tells how old a copy is and `timer` waits for the next fetch.
	pub async fn load(
		pointer: Pointer,
		bundled: &[u8],
		reserved_values: ReservedValuesPolicy,
		payment_asset_ids: PaymentAssetIds,
		records: Box<dyn StackRecords>,
		timer: Arc<dyn Timer>,
		clock: Box<dyn Clock>,
	) -> Result<Self, StackError> {
		let source = start_source(
			pointer,
			bundled,
			reserved_values,
			payment_asset_ids,
			Some(records.as_ref()),
			timer.as_ref(),
			clock.as_ref(),
		)
		.await?;
		Ok(Self::running(source, records, timer, clock))
	}

	/// The [`StackServices`] of the copy [`Self::load`] would start from,
	/// without building a runtime. With no `records`, that is the bundled copy.
	///
	/// Fails as [`Self::load`] does, or with [`StackError::MissingService`].
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn launch_services_on(
		pointer: Pointer,
		bundled: &[u8],
		reserved_values: ReservedValuesPolicy,
		payment_asset_ids: PaymentAssetIds,
		records: Option<&dyn StackRecords>,
		timer: &dyn Timer,
		clock: &dyn Clock,
	) -> Result<StackServices, StackError> {
		start_source(pointer, bundled, reserved_values, payment_asset_ids, records, timer, clock)
			.await?
			.launch_services()
	}

	/// Resolves a stack its build ships no copy of, from its link.
	///
	/// The link may be unsigned, and then trusts whoever serves the
	/// descriptor. Starts from the copy `records` holds, or else fetches the
	/// descriptor through `host` and stores it. That first copy pins the
	/// fields later copies must keep, as a bundled copy does.
	///
	/// Fails with [`StackError::Unreachable`] when there is no stored copy and
	/// the fetch fails, and with the rule a copy breaks when the core cannot
	/// run it. A stored copy that names a reserved value `reserved_values`
	/// does not allow fails the import without a fetch, since that copy pins
	/// the stack. A record that cannot be read, or is not read within a few
	/// seconds, is logged and counts as none, as in [`Self::load`]. The copy
	/// then fetched pins the stack and replaces the stored record if the
	/// store can still write it, so a store whose reads fail should fail its
	/// writes too.
	pub async fn import(
		pointer: &str,
		reserved_values: ReservedValuesPolicy,
		records: Box<dyn StackRecords>,
		host: &dyn StackHost,
		timer: Arc<dyn Timer>,
		clock: Box<dyn Clock>,
	) -> Result<Self, StackError> {
		reserved_values.refuse_extras_that_reserve_nothing()?;
		let pointer = Pointer::from_link(pointer).map_err(StackError::Pointer)?;
		let stack_id = pointer.stack_id();
		let stored = stored_record(records.as_ref(), &stack_id, timer.as_ref()).await;
		let now = unix_now(clock.as_ref());
		let payment_asset_ids = PaymentAssetIds::default();
		let imported = StackSource::import(
			&pointer,
			stored.as_deref(),
			&reserved_values,
			&payment_asset_ids,
			now,
		)?;
		let source = match imported {
			Some(source) => source,
			None => {
				let (mut source, first) = fetch_first_copy(
					pointer,
					reserved_values,
					payment_asset_ids,
					host,
					timer.as_ref(),
					clock.as_ref(),
				)
				.await?;
				let stored = store_record(records.as_ref(), &stack_id, first, timer.as_ref());
				if let Err(GenericError { reason }) = stored.await {
					tracing::warn!("stack descriptor could not be stored: {reason}");
					source.record_not_stored(reason);
				}
				source
			},
		};
		Ok(Self::running(source, records, timer, clock))
	}

	/// Opens an imported stack from the copy in `records`.
	///
	/// An import stored that copy, and nothing is fetched before the stack
	/// starts. On native the refresh refuses a newer copy that lacks a service
	/// or payment asset the host's own features need. `reserved_values` and
	/// `payment_asset_ids` are the build's, and the stack runs under
	/// [`ReservedValuesPolicy::for_imports`].
	///
	/// Fails with [`StackError::RecordUnreadable`] or
	/// [`StackError::NotImported`], and as [`Self::import`] does for a stored
	/// copy that names a reserved value.
	pub async fn open_imported(
		pointer: Pointer,
		reserved_values: ReservedValuesPolicy,
		payment_asset_ids: PaymentAssetIds,
		records: Box<dyn StackRecords>,
		timer: Arc<dyn Timer>,
		clock: Box<dyn Clock>,
	) -> Result<Self, StackError> {
		let reserved_values = reserved_values.for_imports();
		reserved_values.refuse_extras_that_reserve_nothing()?;
		let stored = read_record(records.as_ref(), &pointer.stack_id(), timer.as_ref()).await?;
		let now = unix_now(clock.as_ref());
		let source = StackSource::import(
			&pointer,
			stored.as_deref(),
			&reserved_values,
			&payment_asset_ids,
			now,
		)?
		.ok_or(StackError::NotImported)?;
		#[cfg(not(target_arch = "wasm32"))]
		let source = source.requiring_host_services();
		Ok(Self::running(source, records, timer, clock))
	}

	fn running(
		source: StackSource,
		records: Box<dyn StackRecords>,
		timer: Arc<dyn Timer>,
		clock: Box<dyn Clock>,
	) -> Self {
		Self {
			shared: Arc::new(Shared {
				source: Mutex::new(source),
				records,
				timer,
				clock,
				chain_answers: WakeSignal::default(),
			}),
			task: OnceLock::new(),
			refresh_requests: WakeSignal::default(),
		}
	}

	/// The descriptor of the copy the core runs, for a host's own features.
	///
	/// A newer copy of the same stack replaces it while the core runs. One
	/// that changes the stack waits for the next start, as [`Self::stack`]
	/// does.
	pub fn descriptor(&self) -> Descriptor {
		self.shared.source().descriptor().clone()
	}

	/// Tells the core the host's own features run on `launch_services` until
	/// the host restarts, so [`StackStatus::restart_required`] is set while the
	/// next start's copy no longer [serves](StackServices::still_serves) them.
	/// Call it before [`Self::start`].
	///
	/// Fails with [`StackError::MissingService`] when the running copy lacks a
	/// service the host needs, or for an imported stack the payment asset.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn hold_host_to(&self, launch_services: StackServices) -> Result<(), StackError> {
		self.shared.source().hold_host_to(launch_services)
	}

	/// The services [`Self::hold_host_to`] held the host to, or `None` before
	/// that call.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn host_launched_with(&self) -> Option<StackServices> {
		self.shared.source().host_launched_with().cloned()
	}

	/// Whether the copy is due for a fetch: an hour old, or never fetched, as
	/// a bundled copy is.
	///
	/// A tool that may exit before a background fetch is stored asks this and
	/// awaits [`Self::fetch_now`] before it starts.
	pub fn fetch_is_due(&self) -> bool {
		self.shared.source().next_fetch_in(self.shared.now()) == Some(Duration::ZERO)
	}

	/// Fetches the descriptor through `fetcher` now, whatever the copy's age,
	/// and returns the status once any newer copy is stored.
	///
	/// A newer copy that changes the stack sets
	/// [`StackStatus::restart_required`]. Does nothing while another fetch is
	/// out.
	///
	/// Call it before [`Self::start`]: a refresh loop that wakes while this
	/// fetch is out waits for the next chain answer or [`Self::refresh_now`]
	/// before it fetches again. Once the refresh runs, ask
	/// [`Self::refresh_now`] instead.
	pub async fn fetch_now(&self, fetcher: &dyn StackFetcher) -> StackStatus {
		let request = self.shared.source().forced_fetch(self.shared.now());
		if let Some(request) = request {
			self.shared.fetch(fetcher, request).await;
		}
		self.status()
	}

	/// The [`StackServices`] of the copy the core runs.
	///
	/// Fails with [`StackError::MissingService`] when that copy lacks a
	/// service or contract the host needs, or for an imported stack the payment
	/// asset.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn launch_services(&self) -> Result<StackServices, StackError> {
		self.shared.source().launch_services()
	}

	/// The stack the core runs, with the checks of its chains.
	///
	/// It stays the same for the life of the runtime: a newer copy that
	/// changes it applies at the next start.
	pub fn stack(&self) -> Stack {
		Stack { checks: Some(StackChecks { shared: self.shared.clone() }), ..self.stack_alone() }
	}

	/// The stack the core runs, without the checks of its chains.
	///
	/// Holding it keeps nothing of this refresh alive.
	pub fn stack_alone(&self) -> Stack {
		self.shared.source().stack().clone()
	}

	/// What the host is told about the stack.
	pub fn status(&self) -> StackStatus {
		self.shared.source().status()
	}

	/// Starts refreshing through `host`, on `spawner`, until this value
	/// drops. Reports the current status to `host` first.
	///
	/// Set-once, together with [`Self::start_reporting`]: answers whether this
	/// call started the refresh.
	#[must_use = "`false` means it had been started already and `host` was dropped"]
	pub fn start(&self, host: Box<dyn StackHost>, spawner: &Spawner) -> bool {
		let mut started = false;
		self.task.get_or_init(|| {
			started = true;
			let requests = self.refresh_requests.subscribe();
			spawner.create_task(self.shared.clone().run(host, requests))
		});
		started
	}

	/// Tells `changed` the stack's status, for a host that does not fetch it.
	///
	/// `changed` is called once before this returns, then from a task on
	/// `spawner` each time a chain's answer changes the status, until this
	/// value drops. It has to return promptly and must not call this or
	/// [`Self::start`]. Nothing is fetched.
	///
	/// Set-once, together with [`Self::start`]: answers whether this call
	/// started the reports.
	#[must_use = "`false` means it had been started already and `changed` was dropped"]
	pub fn start_reporting(
		&self,
		changed: Box<dyn Fn(&StackStatus) + Send>,
		spawner: &Spawner,
	) -> bool {
		let mut started = false;
		self.task.get_or_init(|| {
			started = true;
			let changed: Box<dyn Fn(&StackStatus) + Send> = Box::new(move |status| {
				log_status(status);
				changed(status);
			});
			let chain_answers = self.shared.chain_answers.subscribe();
			let reported = self.shared.source().status();
			changed(&reported);
			let reports = self.shared.clone().report(changed, reported, chain_answers);
			spawner.create_task(reports)
		});
		started
	}

	/// Fetches the descriptor now instead of when the copy is old enough.
	///
	/// A host asks when its app returns to the foreground, because a sleeping
	/// device can stretch the wait for the next fetch. Returns at once.
	/// Requests made while a fetch is out lead to one more fetch, not one
	/// each. Does nothing unless [`Self::start`] started the refresh.
	pub fn refresh_now(&self) {
		self.refresh_requests.wake();
	}
}

impl Shared {
	fn source(&self) -> std::sync::MutexGuard<'_, StackSource> {
		self.source.lock().expect("stack source mutex poisoned")
	}

	fn now(&self) -> i64 {
		unix_now(self.clock.as_ref())
	}

	/// Logs an entry the status lists now and wakes the loop, unless the
	/// answer changed nothing. Call it with the source unlocked: a native host
	/// is handed each warning as it is made, and may read the status from
	/// there.
	fn answer_recorded(&self, listing: Listing) {
		match listing {
			Listing::Unchanged => return,
			Listing::Cleared => {},
			Listing::Listed(mismatch) => tracing::warn!("{mismatch}"),
		}
		self.chain_answers.wake();
	}

	async fn run(self: Arc<Self>, host: Box<dyn StackHost>, mut forced: mpsc::Receiver<()>) {
		let mut chain_answers = self.chain_answers.subscribe();
		let mut reported = self.source().status();
		let tell = |status: &StackStatus| {
			log_status(status);
			host.stack_changed(status.clone());
		};
		tell(&reported);
		let mut force = false;
		loop {
			// A chain's answer is reported before the fetch it brings forward,
			// and while a fetch is out: a host may take half a minute to
			// answer one.
			self.report_change(&tell, &mut reported);
			let request = if force {
				self.source().forced_fetch(self.now())
			} else {
				self.source().due_fetch(self.now())
			};
			if let Some(request) = request {
				let mut fetch = core::pin::pin!(self.fetch(host.as_ref(), request));
				while let Either::Right(_) = select(fetch.as_mut(), chain_answers.next()).await {
					self.report_change(&tell, &mut reported);
				}
				self.report_change(&tell, &mut reported);
			}
			let next_fetch_in = self.source().next_fetch_in(self.now());
			let until_due = match next_fetch_in {
				Some(wait) => self.timer.sleep(wait),
				None => pending().boxed(),
			};
			force = futures::select_biased! {
				() = until_due.fuse() => false,
				request = forced.next() => match request {
					Some(()) => true,
					None => return,
				},
				_ = chain_answers.next() => false,
			};
		}
	}

	/// Tells `changed` the status after each chain answer that makes it differ
	/// from `reported`, the status it was told last.
	async fn report(
		self: Arc<Self>,
		changed: Box<dyn Fn(&StackStatus) + Send>,
		mut reported: StackStatus,
		mut chain_answers: mpsc::Receiver<()>,
	) {
		while chain_answers.next().await.is_some() {
			self.report_change(changed.as_ref(), &mut reported);
		}
	}

	/// Tells the host the stack's status when it differs from `reported`.
	fn report_change(&self, tell: &dyn Fn(&StackStatus), reported: &mut StackStatus) {
		let status = self.source().status();
		if status != *reported {
			*reported = status;
			tell(reported);
		}
	}

	/// Makes one fetch through `fetcher` and stores the record it changed.
	async fn fetch(&self, fetcher: &dyn StackFetcher, request: FetchRequest) {
		let response =
			fetcher::ask(fetcher, descriptor_request(request), self.timer.as_ref()).await;
		let (stack_id, write) = {
			let mut source = self.source();
			let write = take_answer(&mut source, &response, self.now());
			(source.stack_id(), write)
		};
		let Some(write) = write else { return };
		match store_record(self.records.as_ref(), &stack_id, write, self.timer.as_ref()).await {
			Ok(()) => self.source().record_stored(),
			Err(GenericError { reason }) => {
				tracing::warn!("stack descriptor could not be stored: {reason}");
				self.source().record_not_stored(reason);
			},
		}
	}
}

/// The source of `pointer`'s stack, from whichever of the copy in `records` and
/// `bundled` [`trinity_stack::StackReader::load`] picks. Checks the policy and
/// the pointer first, and fails as [`StackRefresh::load`] says.
async fn start_source(
	pointer: Pointer,
	bundled: &[u8],
	reserved_values: ReservedValuesPolicy,
	payment_asset_ids: PaymentAssetIds,
	records: Option<&dyn StackRecords>,
	timer: &dyn Timer,
	clock: &dyn Clock,
) -> Result<StackSource, StackError> {
	reserved_values.refuse_extras_that_reserve_nothing()?;
	reserved_values.refuse_unsigned(&pointer)?;
	let stored = match records {
		Some(records) => stored_record(records, &pointer.stack_id(), timer).await,
		None => None,
	};
	StackSource::load(
		pointer,
		bundled,
		stored.as_deref(),
		reserved_values,
		payment_asset_ids,
		unix_now(clock),
	)
}

/// Writes `status` to the device log as the host is told it. Each mismatch
/// is logged in full as a warning when a chain's answer lists it, so this line
/// counts them, and keeps the host's unbounded error text in `last_refresh`
/// last, where the cut to `HOST_SINK_DETAIL_MAX_CHARS` falls.
fn log_status(status: &StackStatus) {
	let StackStatus {
		generation, stale, expired, restart_required, last_refresh, mismatches, ..
	} = status;
	let mismatches = mismatches.len();
	tracing::info!(
		target: markers::STACK_STATUS.target,
		"stack generation {generation}: stale {stale}, expired {expired}, restart required \
		 {restart_required}, mismatches {mismatches}, last refresh {last_refresh:?}",
	);
}

/// The record `records` holds for `stack_id`, or `None` when there is none,
/// when it cannot be read, or when it is not read within
/// [`RECORD_READ_TIMEOUT`]. The last two are logged.
async fn stored_record(
	records: &dyn StackRecords,
	stack_id: &str,
	timer: &dyn Timer,
) -> Option<Vec<u8>> {
	read_record(records, stack_id, timer)
		.await
		.inspect_err(|error| tracing::warn!("{error}"))
		.ok()
		.flatten()
}

/// The record `records` holds for `stack_id`, or `None` when there is none.
///
/// Fails with [`StackError::RecordUnreadable`] when it cannot be read, or is
/// not read within [`RECORD_READ_TIMEOUT`].
pub async fn read_record(
	records: &dyn StackRecords,
	stack_id: &str,
	timer: &dyn Timer,
) -> Result<Option<Vec<u8>>, StackError> {
	let read = records.read_stack_record(stack_id);
	// Started only if the read is still out, so a read that answers at once
	// leaves no wait behind.
	let read_timeout = Box::pin(async { timer.sleep(RECORD_READ_TIMEOUT).await });
	match select(read, read_timeout).await {
		Either::Left((stored, _)) => {
			stored.map_err(|error| StackError::RecordUnreadable { reason: error.reason })
		},
		Either::Right(_) => Err(StackError::RecordUnreadable {
			reason: format!("no answer within {}s", RECORD_READ_TIMEOUT.as_secs()),
		}),
	}
}

/// Fetches the first copy of the stack at `pointer`.
///
/// Returns the stack running that copy and what to store. Fails as
/// [`StackSource::first_fetched`] does.
pub async fn fetch_first_copy(
	pointer: Pointer,
	reserved_values: ReservedValuesPolicy,
	payment_asset_ids: PaymentAssetIds,
	fetcher: &dyn StackFetcher,
	timer: &dyn Timer,
	clock: &dyn Clock,
) -> Result<(StackSource, RecordWrite), StackError> {
	let request = FetchRequest { url: pointer.url().to_string(), if_none_match: None };
	let response = fetcher::ask(fetcher, descriptor_request(request), timer).await;
	let (source, record) = StackSource::first_fetched(
		pointer,
		reserved_values,
		payment_asset_ids,
		served(&response),
		unix_now(clock),
	)?;
	let write = source.record_write(record);
	Ok((source, write))
}

/// Fetches the copy `source`'s publisher serves now, held to `source`'s rules.
///
/// Returns what to store, or `None` when the core took no copy from the server.
/// `source` then says why in [`StackSource::renewal_failure`].
///
/// Sends no `ETag`. A browser fails a request with `If-None-Match` when the
/// server's CORS does not allow that header, and then every retry of the import
/// would fail the same way.
#[must_use = "the record is the copy the next start reads"]
pub async fn fetch_newer_copy(
	source: &mut StackSource,
	fetcher: &dyn StackFetcher,
	timer: &dyn Timer,
	clock: &dyn Clock,
) -> Option<RecordWrite> {
	let FetchRequest { url, .. } = source.forced_fetch(unix_now(clock))?;
	let request = FetchRequest { url, if_none_match: None };
	let response = fetcher::ask(fetcher, descriptor_request(request), timer).await;
	take_answer(source, &response, unix_now(clock)).filter(|_| source.took_served_copy())
}

/// Gives `source` the answer to its fetch, and returns what to store, if
/// [`StackSource::fetched`] returned a record.
fn take_answer(
	source: &mut StackSource,
	response: &Result<StackFetchResponse, String>,
	now_unix_seconds: i64,
) -> Option<RecordWrite> {
	let record = source.fetched(served(response), now_unix_seconds)?;
	Some(source.record_write(record))
}

/// The host's fetch for the descriptor `request` names.
fn descriptor_request(request: FetchRequest) -> StackFetchRequest {
	let FetchRequest { url, if_none_match } = request;
	StackFetchRequest { url, if_none_match, max_bytes: MAX_DESCRIPTOR_BYTES }
}

/// What `response` served, for the reader.
fn served(response: &Result<StackFetchResponse, String>) -> Result<Served<'_>, String> {
	match response {
		Ok(StackFetchResponse::Document { bytes, etag }) => {
			Ok(Served::Document { bytes, etag: etag.as_deref() })
		},
		Ok(StackFetchResponse::NotModified) => Ok(Served::NotModified),
		Err(reason) => Err(reason.clone()),
	}
}

/// Stores `write` in `records` for the stack `stack_id`.
///
/// Fails with the store's error, or once [`STORE_TIMEOUT`] passes without an
/// answer.
pub async fn store_record(
	records: &dyn StackRecords,
	stack_id: &str,
	write: RecordWrite,
	timer: &dyn Timer,
) -> Result<(), GenericError> {
	let RecordWrite { record, check } = write;
	within_store_timeout(records.write_stack_record(stack_id, record, check), timer).await
}

/// `write`'s outcome, or a failure once [`STORE_TIMEOUT`] passes without one.
pub async fn within_store_timeout(
	write: impl Future<Output = Result<(), GenericError>>,
	timer: &dyn Timer,
) -> Result<(), GenericError> {
	match select(core::pin::pin!(write), timer.sleep(STORE_TIMEOUT)).await {
		Either::Left((stored, _)) => stored,
		Either::Right(_) => {
			Err(GenericError { reason: format!("not stored within {}s", STORE_TIMEOUT.as_secs()) })
		},
	}
}

/// The time `clock` tells, in the seconds the descriptor reader takes.
pub fn unix_now(clock: &dyn Clock) -> i64 {
	i64::try_from(clock.unix_secs()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
