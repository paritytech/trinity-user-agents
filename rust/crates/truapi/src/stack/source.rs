//! The descriptor copies behind a running stack: the one the core started
//! from and what each fetch did to it.
//!
//! [`StackSource`] does no I/O. Its caller fetches, stores and tracks time,
//! and [`StackSource`] decides which copy the core runs and what the host is
//! told.

use core::time::Duration;

use trinity_stack::{
	Accepted, CurrentStack, Descriptor, FetchRequest, Pointer, Refresh, Served, StackReader,
	Status, open,
};

#[cfg(not(target_arch = "wasm32"))]
use super::StackServices;
use super::{
	AppIds, ReplaceCheck, ReservedValuesPolicy, Stack, StackError,
	held::{CopyRules, HeldCopy},
};
use crate::chain_runtime::{GenesisHashes, encode_hex};

/// How old a copy gets before the core fetches the descriptor again.
const REFRESH_MAX_AGE_SECS: u64 = 60 * 60;

/// How old a copy gets before the next fetch while [`StackStatus::mismatches`]
/// lists a chain or the DUB.
///
/// After a chain restarts from genesis it has a new hash, and after a People
/// wipe the operator may name another DUB. Until the core has the copy that
/// says so, it refuses the chain, and People refuses the usernames the DUB
/// attests.
const MISMATCH_REFRESH_MAX_AGE_SECS: u64 = 5 * 60;

/// A fetch for the host to make: the stack's descriptor, or the attester of
/// the stack's DUB.
///
/// Send a `GET` to `url` with the host's HTTP client, and answer with what the
/// server sent as a [`StackFetchAnswer`]. Do not follow redirects: the URL
/// rules hold only for the URL the stack's link or its descriptor names, so
/// answer with the redirect itself. Read the body of a `200` only, since the
/// core reads no other. The core decides what the answer serves.
#[derive(Clone)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackFetchRequest {
	/// The URL to fetch.
	pub url: String,
	/// The `ETag` to send as `If-None-Match`, or `None` to fetch without one.
	pub if_none_match: Option<String>,
	/// The largest body the core takes. Stop reading once a body passes it:
	/// the core refuses a longer body, so the rest only costs memory.
	pub max_bytes: u32,
}

/// What the server answered to a [`StackFetchRequest`].
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackFetchAnswer {
	/// The HTTP status code.
	pub status: u16,
	/// The response's `ETag`.
	pub etag: Option<String>,
	/// The response's `Location`, where a redirect leads.
	pub location: Option<String>,
	/// The body of a `200`, up to where the host stopped reading. The core
	/// reads no other answer's body.
	pub body: Vec<u8>,
}

impl StackFetchAnswer {
	/// What this answer to `request` serves.
	///
	/// Only a `200 OK` no longer than `max_bytes` serves the document, and a
	/// `304 Not Modified` serves only a request that sent an `ETag`, since it
	/// vouches for the copy that `ETag` names. Fails with the
	/// [`StackAnswerError`] that says why any other answer serves nothing.
	pub fn into_response(
		self,
		request: &StackFetchRequest,
	) -> Result<StackFetchResponse, StackAnswerError> {
		let Self { status, etag, location, body } = self;
		match status {
			200 if u32::try_from(body.len()).is_ok_and(|length| length <= request.max_bytes) => {
				Ok(StackFetchResponse::Document { bytes: body, etag })
			},
			200 => Err(StackAnswerError::TooLarge(request.max_bytes)),
			304 if request.if_none_match.is_some() => Ok(StackFetchResponse::NotModified),
			300..=399 if status != 304 => Err(StackAnswerError::Redirect { status, location }),
			_ => Err(StackAnswerError::Status(status)),
		}
	}
}

/// Why a [`StackFetchAnswer`] serves nothing.
#[must_use]
#[derive(Debug, PartialEq, derive_more::Display)]
pub enum StackAnswerError {
	/// A `200 OK` body longer than the request's `max_bytes`.
	#[display("larger than {_0} bytes")]
	TooLarge(u32),
	/// A redirect, which the fetch does not follow.
	#[display(
		"HTTP {status} to {}; redirects are not followed",
		location.as_deref().unwrap_or("nowhere")
	)]
	Redirect {
		/// The redirect's status.
		status: u16,
		/// Where it leads, when the server said.
		location: Option<String>,
	},
	/// Any other status, or a `304` to a request that sent no `ETag`.
	#[display("HTTP {_0}")]
	Status(u16),
}

/// What a fetch of the stack's descriptor or its DUB's attester served, as
/// [`StackFetchAnswer::into_response`] reads it.
#[derive(Debug, PartialEq)]
pub enum StackFetchResponse {
	/// `200 OK`.
	Document {
		/// The body as served.
		bytes: Vec<u8>,
		/// The response's `ETag`.
		etag: Option<String>,
	},
	/// `304 Not Modified`.
	NotModified,
}

/// What the last finished fetch of the stack's descriptor came to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackRefreshOutcome {
	/// The published descriptor is the copy the core holds.
	Current,
	/// The descriptor could not be fetched. The core keeps the copy it holds.
	Unreachable {
		/// Why the fetch failed: the host's error, or why its answer serves
		/// no descriptor.
		reason: String,
	},
	/// The published descriptor was refused. The core keeps the copy it holds.
	Refused {
		/// The rule the published descriptor breaks.
		reason: String,
	},
	/// The published descriptor is newer, but the core could not store it.
	/// The next start would not read it, so the core asks for no restart and
	/// stores it again after the next fetch.
	NotStored {
		/// Why the store failed.
		reason: String,
	},
}

/// A difference between the stack's descriptor and what one of its chains or
/// its DUB answered.
#[cfg_attr(not(target_arch = "wasm32"), uniffi::export(Display))]
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackMismatch {
	/// The chain's last connection reached one with a different genesis hash
	/// from the descriptor's, as happens after a chain restarts from genesis.
	/// The core refused that connection.
	#[display(
		"the {role} chain gave genesis hash {}, not {}",
		encode_hex(answered),
		encode_hex(named)
	)]
	GenesisHash {
		/// The chain's role in the descriptor.
		role: String,
		/// The genesis hash the descriptor names.
		named: [u8; 32],
		/// The genesis hash the chain gave.
		answered: [u8; 32],
	},
	/// People's `NetworkSuffix.NetworkSuffix` is not the descriptor's `tld`.
	///
	/// The core derives its identities under `peopl.<tld>` and builds proof
	/// contexts with People's suffix, so an identity derived under one does
	/// not match the other. The core keeps using People.
	#[display("People's NetworkSuffix is \"{answered}\", not the stack's tld \"{named}\"")]
	NetworkSuffix {
		/// The descriptor's `tld`.
		named: String,
		/// The suffix People gave, escaped as [`u8::escape_ascii`] escapes
		/// it: printable ASCII stays as it is, apart from a backslash, single
		/// quote or double quote, which gets a backslash before it, and any
		/// other byte is written as `\t`, `\r`, `\n` or `\xNN`.
		answered: String,
	},
	/// The DUB's attester has no `PeopleLite.AttestationAllowance` entry on
	/// People, or one with none left, and People refuses the usernames the DUB
	/// attests. This happens after a People wipe, until the DUB is attested
	/// again.
	#[display(
		"the DUB at {dub} gave attester {}, which holds no attestations on People",
		encode_hex(attester)
	)]
	DubAttester {
		/// The DUB's base URL, as the descriptor names it.
		dub: String,
		/// The account the DUB gave as its attester.
		attester: [u8; 32],
	},
}

/// What an answer from a chain or the DUB did to [`StackStatus::mismatches`].
#[cfg_attr(test, derive(Debug, PartialEq))]
pub enum Listing {
	/// Nothing: the list is as it was.
	Unchanged,
	/// The entry the list had is gone, because the last answer gives no reason
	/// to list it.
	Cleared,
	/// The list has this entry now.
	Listed(StackMismatch),
}

/// The stack the core runs, and what the host shows and does about it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackStatus {
	/// The verified descriptor the core runs, as plain descriptor JSON with
	/// the fields this core knows. A web host's own features read their chains
	/// and services from it. A native host's take theirs from
	/// `launch_services` and keep them until the host restarts. On a stack
	/// allowed reserved values its light specs are the bundled copy's, or for
	/// an imported stack those of the copy this run started from. It carries
	/// no signature, so a light client opens from the served bytes of a copy
	/// instead. On a stack allowed reserved values that is the bundled one,
	/// whose light specs the core runs. On any other stack the bundled copy
	/// names the chains from before a wipe, and the core does not hand out the
	/// served bytes of a copy it took: a host that follows a wipe on its light
	/// client runs its own stack reader and opens from the copy that reader
	/// accepted, as `truapi_provider::LightStack::open` says.
	pub descriptor: String,
	/// The descriptor's `generation`, which changes when the stack restarts
	/// its chains. An operator can leave it unchanged after a wipe that gave a
	/// chain a new genesis hash, so store data cached for a chain, such as a
	/// light client's database, under the generation and that chain's genesis
	/// hash: data stored under another pair is for a chain that is gone.
	pub generation: String,
	/// The newest copy was past `validUntil` when the core last looked, at
	/// start and after each fetch: show the stack as stale and keep running
	/// on it.
	pub stale: bool,
	/// The newest copy was past `expiresAt` when the core last looked, at
	/// start and after each fetch: the stack has shut down.
	pub expired: bool,
	/// The core stored a newer copy that changes the genesis hash of the relay,
	/// Asset Hub, People or Bulletin chain, the network, the generation, or one
	/// of the host's [`StackServices`](super::StackServices). It runs that copy
	/// from its next start, so build the runtime and read the host's services
	/// again to follow it. A native host also gets it when its
	/// `launch_services` differ from the running copy's: from the first status,
	/// or once the core stores a newer copy that changes their chains or
	/// payment asset. The core runs such a copy at once when it only moves a
	/// chain's endpoints, adds, drops or restarts a chain other than those four,
	/// or changes the payment asset. A copy that changes a field the first copy
	/// pins, such as the TLD, never sets it: the core refuses that copy.
	pub restart_required: bool,
	/// The last finished fetch, or `None` before the first one. A fetch that
	/// changed the stored record finishes once that record is stored or its
	/// store fails; the whole status shows it only from then on.
	pub last_refresh: Option<StackRefreshOutcome>,
	/// Where a chain's or the DUB's last answer differed from the descriptor
	/// the core runs: its chains in the descriptor's order, then People's
	/// `NetworkSuffix`, then the DUB's attester. The suffix and the attester
	/// are listed only once this runtime has read them.
	///
	/// While a chain or the DUB is listed, a started refresh fetches the
	/// descriptor every five minutes instead of every hour. It goes back to
	/// hourly once a copy that replaces every listed genesis hash and the
	/// listed DUB waits for the next start, or the published copy changes a
	/// pinned field, which needs a new build.
	pub mismatches: Vec<StackMismatch>,
}

/// The stack a host build runs: the copy the core started from, and each
/// newer copy a fetch brings.
pub struct StackSource {
	/// What the core checks every copy against.
	rules: CopyRules,
	reader: StackReader,
	/// The fetch the reader handed out when it was loaded.
	first_fetch: Option<FetchRequest>,
	running: HeldCopy,
	/// A newer copy the core runs from its next start, once its record is
	/// stored.
	unstored: Option<HeldCopy>,
	/// A newer copy, stored, that the core runs from its next start.
	next_start: Option<HeldCopy>,
	stale: bool,
	expired: bool,
	last_refresh: Option<StackRefreshOutcome>,
	/// The last answer of each chain that gave a different genesis hash from
	/// the one the running copy names.
	wrong_genesis: Vec<GenesisHashes>,
	/// People's `NetworkSuffix` as last read, or `None` before any read. It is
	/// not stored, so each runtime starts without one.
	people_suffix: Option<Vec<u8>>,
	/// The attester the DUB gave at its last check, when People held no
	/// attestations for it. It is not stored, so each runtime starts without
	/// one.
	unattested_attester: Option<[u8; 32]>,
	/// The status from before the last [`Self::fetched`], shown until the
	/// record it returned is stored or fails to store, so that the host is
	/// never told `Current` for a copy whose store may still fail.
	before_store: Option<StackStatus>,
	/// Whether the record the last [`Self::fetched`] returned only drops the
	/// `ETag` of the copy the core held, after a refused or failed fetch.
	record_drops_etag: bool,
	/// Whether the last copy the server gave changes a pinned field. Only a
	/// new build takes such a copy, so fetching it sooner brings nothing.
	needs_a_new_build: bool,
	/// What the host's own features launched with, once the host says.
	#[cfg(not(target_arch = "wasm32"))]
	host_launched_with: Option<StackServices>,
	/// Whether a fetched copy has to name every service the host's own features
	/// need, once [`Self::requiring_host_services`] says so.
	#[cfg(not(target_arch = "wasm32"))]
	requires_host_services: bool,
	/// Whether the copy the next start reads gives the host other services than
	/// it launched with, which only a host restart fixes.
	host_must_restart: bool,
	/// The `sequence` of the last copy refused for changing a pinned field.
	/// The server keeps serving such a copy, and every hourly fetch refuses it
	/// again, so the core warns about each copy once.
	warned_of_pinned_change: Option<u32>,
}

impl StackSource {
	/// Starts from `bundled`, the copy the build ships, or `stored`, the
	/// record the last [`Self::fetched`] returned, as [`StackReader::load`]
	/// picks.
	/// `reserved_values` is the build's policy, already checked. Every copy,
	/// bundled, stored or fetched, is held to it, and keeps its chains under
	/// `app_ids`.
	///
	/// Fails when `bundled` is not a stack the core can run, or does not
	/// verify under the pointer's key when the pointer carries one. A stored
	/// record the core would refuse is ignored until the next copy the core
	/// takes replaces it.
	pub fn load(
		pointer: Pointer,
		bundled: &[u8],
		stored: Option<&[u8]>,
		reserved_values: ReservedValuesPolicy,
		app_ids: AppIds,
		now_unix_seconds: i64,
	) -> Result<Self, StackError> {
		let rules = CopyRules::new(pointer, bundled, reserved_values, app_ids)?;
		let stored = stored.filter(|record| match rules.stored_copy(record) {
			Ok(copy) => copy.is_some(),
			Err(error) => {
				tracing::warn!("starting from the bundled stack descriptor: {error}");
				false
			},
		});
		let mut reader = StackReader::new(Refresh::MaxAge(REFRESH_MAX_AGE_SECS));
		reader
			.load(rules.pointer(), Some(bundled), stored)
			.map_err(StackError::Descriptor)?;
		let read = reader.get(rules.pointer(), now_unix_seconds);
		let current = read.current.expect("a reader loaded with a build copy has a copy");
		let running = rules.hold(current.stack)?;
		Ok(Self::running(rules, reader, running, read.fetch, current.stale, current.expired))
	}

	/// Starts a stack its build ships no copy of from `stored`, the record a
	/// fetch returned.
	///
	/// `None` when there is no stored copy, or one the core cannot run for
	/// another reason than below. Fetch the descriptor first then, and start
	/// from [`Self::first_fetched`].
	///
	/// Fails when the stored copy names a reserved value `reserved_values`
	/// does not allow. That copy pins the stack, so a copy fetched instead
	/// must not replace it.
	pub fn import(
		pointer: &Pointer,
		stored: Option<&[u8]>,
		reserved_values: &ReservedValuesPolicy,
		now_unix_seconds: i64,
	) -> Result<Option<Self>, StackError> {
		let mut reader = StackReader::new(Refresh::MaxAge(REFRESH_MAX_AGE_SECS));
		reader
			.load(pointer, None, stored)
			.expect("a reader loads any record without a build copy");
		let read = reader.get(pointer, now_unix_seconds);
		let Some(current) = read.current else {
			return Ok(None);
		};
		match Self::imported(pointer.clone(), reserved_values.clone(), reader, current, read.fetch)
		{
			Ok(source) => Ok(Some(source)),
			Err(error @ (StackError::ReservedTld { .. } | StackError::ReservedGenesis { .. })) => {
				Err(error)
			},
			Err(error) => {
				tracing::warn!("the stored stack descriptor cannot run: {error}");
				Ok(None)
			},
		}
	}

	/// Starts a stack its build ships no copy of from `answer`, the answer to
	/// its first fetch, or why that fetch failed, and returns the record to
	/// store, which goes back to [`Self::import`] as `stored`.
	///
	/// Fails with [`StackError::Unreachable`] when the fetch failed, and with
	/// the rule the copy breaks when the core cannot run it.
	pub fn first_fetched(
		pointer: Pointer,
		reserved_values: ReservedValuesPolicy,
		answer: Result<Served, String>,
		now_unix_seconds: i64,
	) -> Result<(Self, Vec<u8>), StackError> {
		let served = answer.map_err(|reason| StackError::Unreachable { reason })?;
		let mut reader = StackReader::new(Refresh::MaxAge(REFRESH_MAX_AGE_SECS));
		let refreshed = reader
			.fetched(&pointer, served, now_unix_seconds)
			.map_err(StackError::Descriptor)?;
		let record = refreshed.stored.expect("a reader stores the first copy it accepts");
		let Accepted { stack, stale, expired, .. } = refreshed.accepted;
		let current = CurrentStack { stack, stale, expired };
		let mut source = Self::imported(pointer, reserved_values, reader, current, None)?;
		source.last_refresh = Some(StackRefreshOutcome::Current);
		Ok((source, record))
	}

	/// A stack its build ships no copy of, running `current`, the first copy
	/// the core holds, which pins the fields later copies must keep.
	/// `first_fetch` is the fetch `reader` handed out, if any.
	fn imported(
		pointer: Pointer,
		reserved_values: ReservedValuesPolicy,
		reader: StackReader,
		current: CurrentStack,
		first_fetch: Option<FetchRequest>,
	) -> Result<Self, StackError> {
		let CurrentStack { stack, stale, expired } = current;
		let rules = CopyRules::pinned_to(pointer, &stack.descriptor, reserved_values);
		let running = rules.hold(stack)?;
		Ok(Self::running(rules, reader, running, first_fetch, stale, expired))
	}

	fn running(
		rules: CopyRules,
		reader: StackReader,
		running: HeldCopy,
		first_fetch: Option<FetchRequest>,
		stale: bool,
		expired: bool,
	) -> Self {
		Self {
			rules,
			reader,
			first_fetch,
			running,
			unstored: None,
			next_start: None,
			stale,
			expired,
			last_refresh: None,
			wrong_genesis: Vec::new(),
			people_suffix: None,
			unattested_attester: None,
			before_store: None,
			record_drops_etag: false,
			needs_a_new_build: false,
			#[cfg(not(target_arch = "wasm32"))]
			host_launched_with: None,
			#[cfg(not(target_arch = "wasm32"))]
			requires_host_services: false,
			host_must_restart: false,
			warned_of_pinned_change: None,
		}
	}

	/// This source, refusing each fetched copy that lacks a service the host's
	/// own features need. An imported stack has no bundled copy to fill the
	/// gap, so the host could not launch on such a copy.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn requiring_host_services(self) -> Self {
		Self { requires_host_services: true, ..self }
	}

	/// The descriptor of the copy the core runs.
	pub fn descriptor(&self) -> &Descriptor {
		&self.running.descriptor
	}

	/// What identifies the stack. The caller stores its record under it.
	pub fn stack_id(&self) -> String {
		self.rules.pointer().stack_id()
	}

	/// The stack the core runs.
	pub fn stack(&self) -> &Stack {
		&self.running.stack
	}

	/// The DUB the core runs with, filled from the bundled copy as
	/// [`StackServices`] says. It stays the same while the core runs, since a
	/// copy that names another DUB waits for the next start.
	pub fn dub(&self) -> Option<&str> {
		self.running.services.dub()
	}

	/// The [`StackServices`] of the running copy.
	/// [`StackStatus::restart_required`] says which newer copies change them at
	/// once.
	///
	/// Fails with [`StackError::MissingService`] when one is still missing.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn launch_services(&self) -> Result<StackServices, StackError> {
		StackServices::try_from(&self.running)
	}

	/// The [`StackServices`] a host's next start takes: those of the stored
	/// copy that waits for that start, or else of the running copy.
	///
	/// Fails as [`Self::launch_services`] does.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn next_start_services(&self) -> Result<StackServices, StackError> {
		StackServices::try_from(self.next_start.as_ref().unwrap_or(&self.running))
	}

	/// Tells the source the host runs on `launch_services` until it restarts.
	/// From then on [`StackStatus::restart_required`] is set while the next
	/// start's copy gives others.
	///
	/// Fails as [`Self::launch_services`] does.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn hold_host_to(&mut self, launch_services: StackServices) -> Result<(), StackError> {
		self.host_must_restart = self.launch_services()? != launch_services;
		self.host_launched_with = Some(launch_services);
		Ok(())
	}

	/// What the host's own features launched with, `None` until
	/// [`Self::hold_host_to`] sets it.
	#[cfg(not(target_arch = "wasm32"))]
	pub fn host_launched_with(&self) -> Option<&StackServices> {
		self.host_launched_with.as_ref()
	}

	/// Compares what the host's own features launched with against the
	/// running copy, once its record is the one the next start reads.
	#[cfg(not(target_arch = "wasm32"))]
	fn compare_host_with_running(&mut self) {
		if let Some(launched) = &self.host_launched_with {
			let running = self.launch_services().expect(
				"the core switches only to a copy that names the services the copy it held the host to did",
			);
			self.host_must_restart = running != *launched;
		}
	}

	/// What the host is told about the stack.
	///
	/// While the record a [`Self::fetched`] returned is being stored, this is
	/// the status from before that fetch, with the answers of the chains and
	/// the DUB since.
	pub fn status(&self) -> StackStatus {
		let mismatches = self.mismatches();
		if let Some(before) = &self.before_store {
			return StackStatus { mismatches, ..before.clone() };
		}
		StackStatus {
			descriptor: serde_json::to_string(&self.running.descriptor)
				.expect("a descriptor always serialises"),
			generation: self.running.descriptor.generation.clone(),
			stale: self.stale,
			expired: self.expired,
			restart_required: self.next_start.is_some() || self.host_must_restart,
			last_refresh: self.last_refresh.clone(),
			mismatches,
		}
	}

	fn mismatches(&self) -> Vec<StackMismatch> {
		self.wrong_chains()
			.chain(self.wrong_suffix())
			.chain(self.unattested_dub())
			.collect()
	}

	/// The DUB, when the attester it gave at its last check held no
	/// attestations on People.
	fn unattested_dub(&self) -> Option<StackMismatch> {
		let attester = self.unattested_attester?;
		let dub = self.dub()?.to_owned();
		Some(StackMismatch::DubAttester { dub, attester })
	}

	/// People's suffix as last read, when it is not the running copy's `tld`.
	fn wrong_suffix(&self) -> Option<StackMismatch> {
		let tld = self.running.stack.tld();
		let answered =
			self.people_suffix.as_deref().filter(|answered| *answered != tld.as_bytes())?;
		Some(StackMismatch::NetworkSuffix {
			named: tld.to_owned(),
			answered: answered.escape_ascii().to_string(),
		})
	}

	/// The last answer of the chain named by the genesis hash `named`, when
	/// that answer was a different hash.
	fn wrong_answer(&self, named: [u8; 32]) -> Option<&GenesisHashes> {
		self.wrong_genesis.iter().find(|wrong| wrong.named == named)
	}

	/// Whether `copy` names a genesis hash that its chain's last answer did
	/// not give.
	fn names_a_wrong_chain(&self, copy: &HeldCopy) -> bool {
		copy.descriptor
			.chains
			.iter()
			.any(|chain| self.wrong_answer(chain.genesis()).is_some())
	}

	/// The chains of the running copy whose last answer was a different
	/// genesis hash from the one it names, in the copy's order.
	fn wrong_chains(&self) -> impl Iterator<Item = StackMismatch> {
		self.running.descriptor.chains.iter().filter_map(|chain| {
			let named = chain.genesis();
			let answered = self.wrong_answer(named)?.answered;
			Some(StackMismatch::GenesisHash { role: chain.role.clone(), named, answered })
		})
	}

	/// Takes People's `NetworkSuffix.NetworkSuffix` as read from the chain.
	///
	/// Returns what that did to [`Self::status`], which lists the last suffix
	/// read when it is not the running copy's `tld`. The core refuses nothing
	/// over a suffix, so unlike a wrong genesis hash it does not bring the
	/// next fetch forward.
	pub fn people_suffix_answered(&mut self, answered: &[u8]) -> Listing {
		let listed = self.wrong_suffix();
		self.people_suffix = Some(answered.to_vec());
		match self.wrong_suffix() {
			wrong if wrong == listed => Listing::Unchanged,
			Some(wrong) => Listing::Listed(wrong),
			None => Listing::Cleared,
		}
	}

	/// Records the `attester` the DUB gave and the attestations People holds
	/// for it, `0` when People has no entry.
	///
	/// Returns what that did to [`Self::status`], which lists the DUB while
	/// `attestations_left` is `0`.
	pub fn dub_attester_answered(&mut self, attester: [u8; 32], attestations_left: u32) -> Listing {
		let listed = self.unattested_dub();
		self.unattested_attester = (attestations_left == 0).then_some(attester);
		match self.unattested_dub() {
			wrong if wrong == listed => Listing::Unchanged,
			Some(wrong) => Listing::Listed(wrong),
			None => Listing::Cleared,
		}
	}

	/// Records the genesis hash a new connection's chain gave.
	///
	/// Returns what that did to [`Self::status`]. A chain the running copy
	/// does not name changes nothing. While a chain's last answer is wrong
	/// and no copy that names another genesis hash for it waits for the next
	/// start, [`Self::next_fetch_in`] counts to five minutes instead of an
	/// hour.
	pub fn chain_answered(&mut self, hashes: GenesisHashes) -> Listing {
		let GenesisHashes { named, answered } = hashes;
		let chains = &self.running.descriptor.chains;
		let Some(chain) = chains.iter().find(|chain| chain.genesis() == named) else {
			return Listing::Unchanged;
		};
		let entry = self.wrong_genesis.iter().find(|entry| entry.named == named);
		let listed = entry.map(|entry| entry.answered);
		let wrong = (answered != named).then_some(answered);
		if listed == wrong {
			return Listing::Unchanged;
		}
		self.wrong_genesis.retain(|entry| entry.named != named);
		if answered == named {
			return Listing::Cleared;
		}
		self.wrong_genesis.push(hashes);
		Listing::Listed(StackMismatch::GenesisHash { role: chain.role.clone(), named, answered })
	}

	/// The fetch to make now, when the copy is old enough and no fetch is
	/// out. Answer it with [`Self::fetched`].
	#[must_use = "a fetch handed out stays pending until `fetched` answers it"]
	pub fn due_fetch(&mut self, now_unix_seconds: i64) -> Option<FetchRequest> {
		match self.next_fetch_in(now_unix_seconds) {
			Some(Duration::ZERO) => self.forced_fetch(now_unix_seconds),
			_ => None,
		}
	}

	/// How long until [`Self::due_fetch`] has a fetch to make, or `None` while
	/// one is out.
	#[must_use]
	pub fn next_fetch_in(&self, now_unix_seconds: i64) -> Option<Duration> {
		if self.first_fetch.is_some() {
			return Some(Duration::ZERO);
		}
		let until_an_hour_old = self.reader.due_in(self.rules.pointer(), now_unix_seconds)?;
		// Fetching sooner only helps until a copy that fixes the listed chains
		// and DUB waits for the next start.
		let chain_is_wrong = self.wrong_chains().next().is_some();
		let dub_is_wrong = self.unattested_dub().is_some();
		let waiting_copy_fixes = self.next_start.as_ref().is_some_and(|next| {
			let fixes_chains = !chain_is_wrong || !self.names_a_wrong_chain(next);
			let fixes_dub = !dub_is_wrong || next.services.dub() != self.dub();
			fixes_chains && fixes_dub
		});
		let sooner_helps = !waiting_copy_fixes && !self.needs_a_new_build;
		let max_age = if (chain_is_wrong || dub_is_wrong) && sooner_helps {
			MISMATCH_REFRESH_MAX_AGE_SECS
		} else {
			REFRESH_MAX_AGE_SECS
		};
		let sooner_by = REFRESH_MAX_AGE_SECS - max_age;
		Some(Duration::from_secs(until_an_hour_old.saturating_sub(sooner_by)))
	}

	/// A fetch to make now whatever the copy's age, unless one is out. Answer
	/// it with [`Self::fetched`].
	#[must_use = "a fetch handed out stays pending until `fetched` answers it"]
	pub fn forced_fetch(&mut self, now_unix_seconds: i64) -> Option<FetchRequest> {
		self.first_fetch
			.take()
			.or_else(|| self.reader.refresh(self.rules.pointer(), now_unix_seconds))
	}

	/// Takes the answer to a fetch, or why the fetch failed, and returns the
	/// record to store when it changed. Store it, then call
	/// [`Self::record_stored`], or [`Self::record_not_stored`] when the store
	/// failed. Until then [`Self::status`] shows the status from before this
	/// fetch. The record goes back to [`Self::load`] as `stored`.
	///
	/// A copy the core cannot run, or that changes a pinned field, is refused
	/// and not stored. So is one that lacks a service the host needs, when the
	/// source is [`Self::requiring_host_services`]. After a refused or failed fetch the record
	/// holds the copy the core already had, without its `ETag`.
	#[must_use = "the record is the copy the next start reads"]
	pub fn fetched(
		&mut self,
		answer: Result<Served, String>,
		now_unix_seconds: i64,
	) -> Option<Vec<u8>> {
		// The reader judges every later fetch against a copy it takes, so one
		// the core refuses never reaches it.
		let (served, unusable) = match answer {
			Ok(served) => {
				let refusal = self.refusal(served);
				self.needs_a_new_build =
					matches!(refusal, Some((StackError::PinnedFieldChanged { .. }, _)));
				if let Some((error @ StackError::PinnedFieldChanged { .. }, sequence)) = &refusal &&
					self.warned_of_pinned_change != Some(*sequence)
				{
					self.warned_of_pinned_change = Some(*sequence);
					tracing::warn!(
						"refused a copy of the stack descriptor: {error}; if its operator did \
						 not publish it, the stack's key or server is compromised"
					);
				}
				match refusal {
					Some((error, _)) => {
						let reason = error.to_string();
						(Served::Unreachable, Some(StackRefreshOutcome::Refused { reason }))
					},
					None => (served, None),
				}
			},
			Err(reason) => (Served::Unreachable, Some(StackRefreshOutcome::Unreachable { reason })),
		};
		let refreshed = match self.reader.fetched(self.rules.pointer(), served, now_unix_seconds) {
			Ok(refreshed) => refreshed,
			Err(error) => {
				self.last_refresh =
					Some(StackRefreshOutcome::Refused { reason: error.to_string() });
				return None;
			},
		};
		let accepted = refreshed.accepted;
		let outcome = unusable.unwrap_or_else(|| match &accepted.status {
			Status::Updated | Status::Unchanged => StackRefreshOutcome::Current,
			status @ Status::Unreachable => {
				StackRefreshOutcome::Unreachable { reason: status.code().to_string() }
			},
			Status::Refused(error) => StackRefreshOutcome::Refused { reason: error.to_string() },
			status @ (Status::Conflict | Status::Rollback) => {
				StackRefreshOutcome::Refused { reason: status.code().to_string() }
			},
		});
		let drops_etag = matches!(accepted.status, Status::Unreachable);
		let held = match self.rules.hold(accepted.stack) {
			Ok(held) => held,
			Err(error) => {
				self.last_refresh = Some(match outcome {
					StackRefreshOutcome::Current => {
						StackRefreshOutcome::Refused { reason: error.to_string() }
					},
					outcome => outcome,
				});
				return None;
			},
		};
		if refreshed.stored.is_some() {
			self.before_store = Some(self.status());
		}
		self.last_refresh = Some(outcome);
		self.record_drops_etag = drops_etag;
		self.stale = accepted.stale;
		self.expired = accepted.expired;
		if self.running.runs_as(&held) {
			self.running = held;
			self.unstored = None;
			self.next_start = None;
		} else if refreshed.stored.is_some() {
			self.unstored = Some(held);
		}
		refreshed.stored
	}

	/// Says the record the last [`Self::fetched`] returned is stored. A newer
	/// copy that waits for the next start is reported only from here on: a
	/// host told to restart before the record is stored would start from the
	/// old copy again.
	pub fn record_stored(&mut self) {
		self.before_store = None;
		if let Some(copy) = self.unstored.take() {
			self.next_start = Some(copy);
		}
		#[cfg(not(target_arch = "wasm32"))]
		self.compare_host_with_running();
	}

	/// Says the record the last [`Self::fetched`] returned could not be
	/// stored, and why.
	///
	/// It shows in [`StackStatus::last_refresh`] only after a fetch that came
	/// to `Current`. A refused or failed fetch stays reported as such.
	pub fn record_not_stored(&mut self, reason: String) {
		self.before_store = None;
		if self.last_refresh == Some(StackRefreshOutcome::Current) {
			self.last_refresh = Some(StackRefreshOutcome::NotStored { reason });
		}
	}

	/// The check for storing `record`, which [`Self::fetched`] returned.
	///
	/// A record that only drops the `ETag` of the copy the core held replaces
	/// no record the core ignores, since that record may be another build's.
	pub fn replace_check(&self, record: &[u8]) -> ReplaceCheck {
		if self.record_drops_etag {
			ReplaceCheck::without_etag(self.rules.clone(), record)
		} else {
			ReplaceCheck::new(self.rules.clone(), record)
		}
	}

	/// Why the core refuses a served document that verifies under the
	/// pointer, with the document's `sequence`. `None` when the core takes it
	/// or the reader refuses it.
	fn refusal(&self, served: Served) -> Option<(StackError, u32)> {
		let Served::Document { bytes, .. } = served else { return None };
		let verified = open(bytes, self.rules.pointer()).ok()?;
		let sequence = verified.descriptor.sequence;
		let taken = self.rules.hold(verified);
		#[cfg(not(target_arch = "wasm32"))]
		let taken = taken.and_then(|copy| {
			if self.requires_host_services {
				StackServices::try_from(&copy)?;
			}
			Ok(copy)
		});
		taken.err().map(|error| (error, sequence))
	}
}

#[cfg(test)]
mod tests;
