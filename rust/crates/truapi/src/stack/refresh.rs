//! Keeps the stack's descriptor current while the core runs.
//!
//! [`StackRefresh::load`] resolves the stack the core starts on without
//! touching the network. [`StackRefresh::start`] then fetches the descriptor
//! through the host, in the background, whenever the copy is old enough. Given
//! the runtime's reads of People, it also checks the DUB's attester against
//! People. A host that does not fetch it is still told the stack's status,
//! through [`StackRefresh::start_reporting`].

use core::time::Duration;
use std::sync::{Arc, Mutex, OnceLock};

use futures::{
	FutureExt, StreamExt,
	channel::mpsc,
	future::{Either, pending, select},
};
use trinity_stack::{Descriptor, FetchRequest, Pointer, Served};
use truapi::latest::GenericError;

use super::{
	ReservedValuesPolicy, Stack, StackError, StackFetchRequest, StackFetchResponse, StackRecords,
	StackStatus,
	dub_attester::{self, PeopleStorage},
	fetcher::{self, StackFetcher},
	source::{Listing, StackSource},
};
#[cfg(not(target_arch = "wasm32"))]
use super::{StackServices, dub_attester::DubCheckError};
use crate::{
	BackgroundTask, Spawner,
	chain_runtime::{GenesisCheck, GenesisHashes},
	time::{Clock, Timer},
	wake::WakeSignal,
};

/// The largest descriptor the core reads.
const MAX_DESCRIPTOR_BYTES: u32 = 1024 * 1024;

/// How long the DUB check waits before it asks again, while the DUB or People
/// cannot be reached or the DUB's attester holds no attestations.
const DUB_CHECK_INTERVAL: Duration = Duration::from_mins(5);

/// How long the DUB check waits before it asks again once the DUB passed. The
/// attester's attestations can run out while the core runs.
const DUB_RECHECK_INTERVAL: Duration = Duration::from_hours(1);

/// How long a record's store has to finish before it counts as failed. A
/// store that never finished would hold the loop, and no later fetch could
/// start.
const STORE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long building a runtime waits for the stored record. A host whose
/// storage never answers would otherwise keep the runtime from starting, so
/// past this the core starts as if it stored none.
const RECORD_READ_TIMEOUT: Duration = Duration::from_secs(5);

/// What a host does for the stack the core runs: fetch its descriptor and
/// its DUB's attester, and show what the core reports about it. After a failed fetch the core keeps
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
	/// Asks the refresh loop for a fetch now, and the DUB check to ask again.
	/// Both end once this drops.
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
		records: Box<dyn StackRecords>,
		timer: Arc<dyn Timer>,
		clock: Box<dyn Clock>,
	) -> Result<Self, StackError> {
		let source = start_source(
			pointer,
			bundled,
			reserved_values,
			Some(records.as_ref()),
			timer.as_ref(),
			clock.as_ref(),
		)
		.await?;
		Ok(Self::running(source, records, timer, clock))
	}

	/// The [`StackServices`] of the copy [`Self::load`] would start a runtime
	/// from, on `records` or on `bundled` alone when there are none, without
	/// building that runtime.
	///
	/// Fails as [`Self::load`] does, or with [`StackError::MissingService`]
	/// when a service or contract the host needs is missing.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn launch_services_on(
		pointer: Pointer,
		bundled: &[u8],
		reserved_values: ReservedValuesPolicy,
		records: Option<&dyn StackRecords>,
		timer: &dyn Timer,
		clock: &dyn Clock,
	) -> Result<StackServices, StackError> {
		start_source(pointer, bundled, reserved_values, records, timer, clock)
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
		let source = match StackSource::import(&pointer, stored.as_deref(), &reserved_values, now)?
		{
			Some(source) => source,
			None => {
				let request = FetchRequest { url: pointer.url().to_string(), if_none_match: None };
				let response =
					fetcher::ask(host, descriptor_request(request), timer.as_ref()).await;
				let now = unix_now(clock.as_ref());
				let (mut source, record) =
					StackSource::first_fetched(pointer, reserved_values, served(&response), now)?;
				let check = source.replace_check(&record);
				let write = records.write_stack_record(&stack_id, record, check);
				if let Err(reason) = within_store_timeout(write, timer.as_ref()).await {
					tracing::warn!("stack descriptor could not be stored: {reason}");
					source.record_not_stored(reason);
				}
				source
			},
		};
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

	/// Says the host's own features run on `launch_services` for the life of
	/// the runtime, so [`StackStatus::restart_required`] is set while the copy
	/// the next start reads gives them others. Call it before [`Self::start`],
	/// which reports the status.
	///
	/// Fails with [`StackError::MissingService`] when the copy the core runs
	/// lacks a service or contract the host needs.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn hold_host_to(&self, launch_services: StackServices) -> Result<(), StackError> {
		self.shared.source().hold_host_to(launch_services)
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

	/// Checks the DUB of `services`, which the host's own features took at
	/// launch, before a username claim, as `stack::check_dub_for_claim` does,
	/// and returns the attester the claim names.
	///
	/// When People holds no attestations for the attester, fetches the
	/// descriptor through `fetcher`, as [`Self::fetch_now`] does, before it
	/// refuses. Fails with [`DubCheckError::RestartRequired`] when the copy the
	/// next start reads names another DUB or People chain than `services`, and
	/// with [`DubCheckError::OutOfService`] when it names the same ones or
	/// lacks a service the host needs.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn check_dub_for_claim(
		&self,
		services: &StackServices,
		fetcher: &dyn StackFetcher,
		people: &dyn PeopleStorage,
	) -> Result<[u8; 32], DubCheckError> {
		let timer = self.shared.timer.as_ref();
		let checked = dub_attester::check_dub_for_claim(services, fetcher, people, timer).await;
		let Err(DubCheckError::OutOfService { .. }) = checked else { return checked };
		self.fetch_now(fetcher).await;
		let next_start = self.shared.source().next_start_services();
		match next_start {
			Ok(next)
				if next.dub != services.dub ||
					next.people_genesis() != services.people_genesis() =>
			{
				Err(DubCheckError::RestartRequired)
			},
			Ok(_) => checked,
			Err(error) => {
				tracing::debug!("the copy the next start reads cannot run the host: {error}");
				checked
			},
		}
	}

	/// The stack the core runs, with the checks of its chains.
	///
	/// It stays the same for the life of the runtime: a newer copy that
	/// changes it applies at the next start.
	pub fn stack(&self) -> Stack {
		let stack = self.shared.source().stack().clone();
		Stack { checks: Some(StackChecks { shared: self.shared.clone() }), ..stack }
	}

	/// What the host is told about the stack.
	pub fn status(&self) -> StackStatus {
		self.shared.source().status()
	}

	/// Starts refreshing through `host`, on `spawner`, until this value
	/// drops. Reports the current status to `host` first.
	///
	/// With `people`, the runtime's reads of People, it also checks the DUB of
	/// the copy it runs. It fetches the DUB's attester through `host`
	/// and lists the DUB in [`StackStatus::mismatches`] while People holds no
	/// attestations for that attester. It asks again every five minutes while
	/// the DUB or People cannot be reached or the DUB is listed, an hour after
	/// the DUB passes, and whenever [`Self::refresh_now`] asks.
	///
	/// Set-once, together with [`Self::start_reporting`]: answers whether this
	/// call started the refresh.
	#[must_use = "`false` means it had been started already and `host` and `people` were dropped"]
	pub fn start(
		&self,
		host: Box<dyn StackHost>,
		people: Option<Box<dyn PeopleStorage>>,
		spawner: &Spawner,
	) -> bool {
		let mut started = false;
		self.task.get_or_init(|| {
			started = true;
			let requests = self.refresh_requests.subscribe();
			let dub_requests = self.refresh_requests.subscribe();
			let run = self.shared.clone().run(host, people, requests, dub_requests);
			spawner.create_task(run)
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
			let chain_answers = self.shared.chain_answers.subscribe();
			let reported = self.shared.source().status();
			changed(&reported);
			let reports = self.shared.clone().report(changed, reported, chain_answers);
			spawner.create_task(reports)
		});
		started
	}

	/// Fetches the descriptor now instead of when the copy is old enough. A
	/// refresh that checks the DUB asks it again too.
	///
	/// A host asks when its app returns to the foreground, because a sleeping
	/// device can stretch the wait for the next fetch. Returns at once.
	/// Requests made while a fetch or a DUB check is out lead to one more,
	/// not one each. Does nothing unless [`Self::start`] started the refresh.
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

	/// Runs the refresh through `host` until `forced` closes. Given People's
	/// reads in `people`, it also checks the DUB, and checks it again
	/// whenever `dub_forced` asks.
	async fn run(
		self: Arc<Self>,
		host: Box<dyn StackHost>,
		people: Option<Box<dyn PeopleStorage>>,
		forced: mpsc::Receiver<()>,
		dub_forced: mpsc::Receiver<()>,
	) {
		let refresh = core::pin::pin!(self.refresh(host.as_ref(), forced));
		let Some(people) = people else { return refresh.await };
		let check = self.check_dub(host.as_ref(), people.as_ref(), dub_forced);
		let check = core::pin::pin!(check);
		// The check returns at once when the copy names no DUB, and the
		// refresh goes on alone.
		if let Either::Right(((), refresh)) = select(refresh, check).await {
			refresh.await;
		}
	}

	/// Fetches the descriptor whenever it is due or `forced` asks, and tells
	/// `host` each change of status, until `forced` closes.
	async fn refresh(&self, host: &dyn StackHost, mut forced: mpsc::Receiver<()>) {
		let mut chain_answers = self.chain_answers.subscribe();
		let mut reported = self.source().status();
		let tell = |status: &StackStatus| host.stack_changed(status.clone());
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
				let mut fetch = core::pin::pin!(self.fetch(host, request));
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

	/// Checks the DUB of the copy the core runs: asks it for its attester
	/// through `host`, then People, through `people`, for the attester's
	/// attestations. Asks again every [`DUB_CHECK_INTERVAL`] while the DUB or
	/// People cannot be reached, or People holds none, [`DUB_RECHECK_INTERVAL`]
	/// after the DUB passes, and at once when `forced` asks. Returns once
	/// `forced` closes, or at once when the copy names no DUB.
	async fn check_dub(
		&self,
		host: &dyn StackHost,
		people: &dyn PeopleStorage,
		mut forced: mpsc::Receiver<()>,
	) {
		let Some(url) = self.source().dub().and_then(dub_attester::attester_url) else { return };
		loop {
			let passed = match self.ask_dub(host, people, &url).await {
				Ok((attester, attestations_left)) => {
					let listing = self.source().dub_attester_answered(attester, attestations_left);
					self.answer_recorded(listing);
					attestations_left > 0
				},
				Err(reason) => {
					tracing::debug!("the DUB's attester could not be checked: {reason}");
					false
				},
			};
			let wait = if passed { DUB_RECHECK_INTERVAL } else { DUB_CHECK_INTERVAL };
			futures::select_biased! {
				() = self.timer.sleep(wait).fuse() => {},
				request = forced.next() => if request.is_none() { return },
			}
		}
	}

	/// The attester the DUB's endpoint at `url` gives, and the attestations
	/// People holds for it. Fails with why either could not be read.
	async fn ask_dub(
		&self,
		host: &dyn StackHost,
		people: &dyn PeopleStorage,
		url: &str,
	) -> Result<([u8; 32], u32), String> {
		let timer = self.timer.as_ref();
		let attester = dub_attester::ask_attester(url, host, timer).await?;
		let attestations_left = dub_attester::read_attestations(attester, people, timer).await?;
		Ok((attester, attestations_left))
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
			let write = source.fetched(served(&response), self.now()).map(|record| {
				let check = source.replace_check(&record);
				(record, check)
			});
			(source.stack_id(), write)
		};
		let Some((record, check)) = write else { return };
		let write = self.records.write_stack_record(&stack_id, record, check);
		match within_store_timeout(write, self.timer.as_ref()).await {
			Ok(()) => self.source().record_stored(),
			Err(reason) => {
				tracing::warn!("stack descriptor could not be stored: {reason}");
				self.source().record_not_stored(reason);
			},
		}
	}
}

/// The source of `pointer`'s stack: the copy `records` holds or `bundled`, as
/// [`trinity_stack::StackReader::load`] picks. Checks the policy and the
/// pointer before it reads `records`, and fails as [`StackRefresh::load`] says.
async fn start_source(
	pointer: Pointer,
	bundled: &[u8],
	reserved_values: ReservedValuesPolicy,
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
	StackSource::load(pointer, bundled, stored.as_deref(), reserved_values, unix_now(clock))
}

/// The record `records` holds for `stack_id`, or `None` when there is none,
/// when it cannot be read, or when it is not read within
/// [`RECORD_READ_TIMEOUT`]. The last two are logged.
async fn stored_record(
	records: &dyn StackRecords,
	stack_id: &str,
	timer: &dyn Timer,
) -> Option<Vec<u8>> {
	let read = records.read_stack_record(stack_id);
	// Started only if the read is still out, so a read that answers at once
	// leaves no wait behind.
	let read_timeout = Box::pin(async { timer.sleep(RECORD_READ_TIMEOUT).await });
	let reason = match select(read, read_timeout).await {
		Either::Left((Ok(stored), _)) => return stored,
		Either::Left((Err(error), _)) => error.reason,
		Either::Right(_) => format!("no answer within {}s", RECORD_READ_TIMEOUT.as_secs()),
	};
	tracing::warn!("stored stack descriptor could not be read: {reason}");
	None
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

/// `write`'s outcome, or a failure once [`STORE_TIMEOUT`] passes without one.
async fn within_store_timeout(
	write: impl Future<Output = Result<(), GenericError>>,
	timer: &dyn Timer,
) -> Result<(), String> {
	match select(core::pin::pin!(write), timer.sleep(STORE_TIMEOUT)).await {
		Either::Left((stored, _)) => stored.map_err(|error| error.reason),
		Either::Right(_) => Err(format!("not stored within {}s", STORE_TIMEOUT.as_secs())),
	}
}

fn unix_now(clock: &dyn Clock) -> i64 {
	i64::try_from(clock.unix_secs()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
