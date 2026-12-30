//! The rules native and web hosts share for a stack a person picks from a link.
//!
//! [`BuildConfig::import`] imports the stack, on native through
//! `BuildConfig::import_with_chain_facts`, and [`BuildConfig::open`] opens
//! it, or the build's own, on each start.

#[cfg(not(target_arch = "wasm32"))]
use core::time::Duration;
use std::sync::Arc;

use trinity_stack::{Descriptor, Pointer};
use url::Url;

use super::{
	BuildConfig, Stack, StackError, StackFetcher, StackRecords, StackRefresh, records::RecordWrite,
	refresh, source::StackSource,
};
#[cfg(not(target_arch = "wasm32"))]
use super::{ChainFactsReadError, PaymentAsset, StackChainFacts, StackServices};
#[cfg(not(target_arch = "wasm32"))]
use crate::{Spawner, store::Db, time::Backoff};
use crate::{
	display_text,
	time::{RealTimer, SystemClock, Timer},
};

/// Longest reason a [`StackImportError`] takes from the error that caused it;
/// the rest is dropped.
const MAX_REASON_CHARS: usize = 512;

/// How long an import waits for the stack's chains. A person waits on it, so
/// chains that never answer have to end it. At 780 kbps the metadata of Asset
/// Hub, People and Bulletin takes 30 s.
#[cfg(not(target_arch = "wasm32"))]
const CHAIN_READ_TIMEOUT: Duration = Duration::from_secs(60);

/// The pauses before an import asks a chain's nodes again. They are short
/// because a person waits.
#[cfg(not(target_arch = "wasm32"))]
const CHAIN_READ_PAUSES: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(1));

/// What a host shows a person before it first runs a stack they imported.
///
/// The host also says the stack is imported, because `name` is whatever the
/// stack calls itself.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackImportPrompt {
	/// The descriptor's `name`, without control characters, line breaks,
	/// bidirectional overrides, zero width spaces or tag characters, and cut to
	/// 128 characters. Empty when nothing visible remains.
	pub name: String,
	/// Whether the link carries no key, so whoever serves the descriptor
	/// decides what it says.
	pub unsigned: bool,
	/// Whether the link or a URL the descriptor names is `http` or `ws`.
	///
	/// Someone on the same network can then read and change what that URL
	/// serves. For an unsigned stack behind an `http` link, that is the
	/// descriptor itself. A link allows `http` only for a private IP address.
	///
	/// The descriptor's URLs are its chains' RPC endpoints and spec files, and
	/// its services. A fork's source is another stack's descriptor and does not
	/// count.
	pub local_unencrypted: bool,
	/// Whether the stack uses the TLD of the stack the build ships. Accounts
	/// derive from the seed and the TLD, so it then sees the same accounts.
	pub shares_bundled_tld: bool,
}

impl StackImportPrompt {
	/// The prompt for the stack at `pointer` whose descriptor is `descriptor`,
	/// in a build whose own stack has the TLD `bundled_tld`.
	fn new(pointer: &Pointer, descriptor: &Descriptor, bundled_tld: &str) -> Self {
		let unencrypted = |url: &Url| matches!(url.scheme(), "http" | "ws");
		let chain_urls = descriptor.chains.iter().flat_map(|chain| {
			let specs = [&chain.light_spec, &chain.full_spec];
			chain.rpc.iter().chain(specs.into_iter().flatten().map(|spec| &spec.url))
		});
		let service_urls = descriptor.services.iter().flat_map(|service| &service.urls);
		let mut descriptor_urls = chain_urls.chain(service_urls);
		Self {
			name: super::display_name(&descriptor.name),
			unsigned: pointer.key().is_none(),
			local_unencrypted: unencrypted(pointer.url()) ||
				descriptor_urls.any(|url| Url::parse(url).is_ok_and(|url| unencrypted(&url))),
			shares_bundled_tld: descriptor.tld == bundled_tld,
		}
	}
}

/// Why an import failed, so a host can tell the person what to do about it.
///
/// A `reason` can quote the link, its descriptor, its server or a chain's
/// node. Such a reason is made safe to show as [`StackImportPrompt::name`] is,
/// and cut to 512 characters.
#[must_use]
#[derive(Debug, PartialEq, derive_more::Display, derive_more::Error, strum::IntoStaticStr)]
#[strum(serialize_all = "camelCase")]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
pub enum StackImportError {
	/// What the host passed is refused, such as the build config or the bundled
	/// copy. The person cannot fix it.
	#[display("{reason}")]
	Invalid {
		/// What was refused, and why.
		reason: String,
	},
	/// The imported link is not a stack link.
	#[display("{reason}")]
	InvalidLink {
		/// Why the link does not read.
		reason: String,
	},
	/// The link names another stack than the build's own, and the build does
	/// not accept imported stacks.
	#[display("this build does not accept imported stacks")]
	ImportsNotAccepted,
	/// There is no stored copy the core can run, and the descriptor could not
	/// be fetched. Or, on native, a chain the app needs could not be read, or the
	/// core could not start the runtime it reads them on. Trying again later may
	/// work.
	#[display("{reason}")]
	Unreachable {
		/// The host's error, which of the core's limits the answer broke, or
		/// which chain could not be read.
		reason: String,
	},
	/// The core or the app cannot run the stack. Its descriptor breaks a rule,
	/// does not verify under the link's key, names a reserved value or, on
	/// native, lacks a service the host's own features need, names no payment
	/// asset the app can use, names one the core cannot read from its chain, or
	/// names another genesis hash than a chain gives. If a stored copy lacks that
	/// service or asset, `reason` does not say why there is no newer copy. Trying
	/// again later may work if the server could not be reached, but not while it
	/// serves a copy on another TLD.
	#[display("{reason}")]
	Refused {
		/// The rule the stack breaks, or what its chains say that does not fit.
		reason: String,
	},
	/// The descriptor is past its `expiresAt`, and the core got no renewed copy
	/// it accepts.
	#[display("the stack's descriptor expired")]
	Expired {
		/// Why there is no renewed copy, which decides whether trying again can
		/// work.
		renewal: RenewalFailure,
	},
	/// The fetched copy, or what the stack's chains say of themselves, could not
	/// be stored, or was not stored within half a minute. If this was the
	/// stack's first import, a later start may find no copy to open. If it was
	/// meant to renew a copy from an earlier import, the older copy still opens.
	#[display("the stack could not be stored: {reason}")]
	NotStored {
		/// The store's error, or the wait that passed.
		reason: String,
	},
	/// The store the copy goes in could not be opened or read.
	#[display("{reason}")]
	StorageUnavailable {
		/// The store's error, or the wait that passed.
		reason: String,
	},
}

/// Why an import got no copy to renew an expired one with.
#[derive(Debug, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "camelCase")]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum RenewalFailure {
	/// The descriptor could not be fetched. Trying again later may work.
	Unreachable,
	/// The server gives a copy on another TLD than the stored one. The
	/// publisher moved the stack, or someone else controls what the server
	/// gives.
	///
	/// Accounts derive under the TLD, so the stored copy pins it, and trying
	/// again fails while the server gives that copy. To run it, the host first
	/// imports the stack into empty storage, in another directory on native,
	/// because the core may refuse the copy for another reason too. If that
	/// works and the person agrees, the host deletes all of the stack's old
	/// storage and uses the new one, which loses what the person did there.
	TldChanged,
	/// The publisher's own copy is expired, or the core refuses it for another
	/// reason. Trying again works only once they publish a new one.
	NoUsableCopy,
}

impl From<StackError> for StackImportError {
	fn from(error: StackError) -> Self {
		let reason = shown_reason(&error.to_string());
		match error {
			StackError::Pointer(_) => Self::InvalidLink { reason },
			StackError::ImportsNotAccepted => Self::ImportsNotAccepted,
			StackError::Unreachable { .. } => Self::Unreachable { reason },
			StackError::RecordUnreadable { .. } => Self::StorageUnavailable { reason },
			StackError::Unsigned |
			StackError::AllowedWithExtras |
			StackError::UnsupportedReservedTld { .. } => Self::Invalid { reason },
			StackError::Descriptor(_) |
			StackError::MissingChain { .. } |
			StackError::ZeroGenesis { .. } |
			StackError::EmptyIdentity { .. } |
			StackError::InvalidTld { .. } |
			StackError::TakenTld { .. } |
			StackError::ReservedTld { .. } |
			StackError::ReservedGenesis { .. } |
			StackError::PinnedFieldChanged { .. } |
			StackError::NotImported |
			StackError::MissingService { .. } => Self::Refused { reason },
		}
	}
}

#[cfg(not(target_arch = "wasm32"))]
impl From<ChainFactsReadError> for StackImportError {
	fn from(error: ChainFactsReadError) -> Self {
		let reason = shown_reason(&error.to_string());
		if error.is_permanent() { Self::Refused { reason } } else { Self::Unreachable { reason } }
	}
}

/// `reason` made safe to show a person.
fn shown_reason(reason: &str) -> String {
	display_text::sanitize_for_display(reason, MAX_REASON_CHARS).unwrap_or_default()
}

/// The outcome of an import.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackImport {
	/// The link names the build's own stack, or there is no link. Nothing was
	/// stored. A host that runs another stack asks the person before it switches
	/// to this one.
	Bundled,
	/// A copy of the stack is stored. The host runs it once the person confirms
	/// `prompt`, also when they confirmed this stack before.
	///
	/// The host remembers which stacks the person confirmed, because importing a
	/// stack again gives the same answer. It deletes the storage of a stack they
	/// decline, unless they had confirmed that stack before.
	Imported {
		/// What the host shows before it runs the stack.
		prompt: StackImportPrompt,
	},
}

/// When an import fetches the descriptor.
#[derive(PartialEq)]
enum Fetch {
	/// Only if no stored copy can be offered.
	IfNeeded,
	/// Also if one can, because its chains could not be read.
	#[cfg(not(target_arch = "wasm32"))]
	Always,
}

/// The copy an import settled on, before it stores anything.
struct FoundStack {
	source: StackSource,
	/// The record to store, when the import fetched the copy.
	fetched: Option<RecordWrite>,
	prompt: StackImportPrompt,
}

impl FoundStack {
	/// What the chains an app needs say of themselves, or `None` when `db`
	/// already has it for this copy.
	#[cfg(not(target_arch = "wasm32"))]
	async fn read_missing_facts(
		&self,
		db: &Db,
		spawner: Spawner,
	) -> Result<Option<StackChainFacts>, StackImportError> {
		let services = services_on_needed_chains(&self.source)?;
		let stored = StackChainFacts::stored(db, &services)
			.await
			.map_err(|error| StackImportError::StorageUnavailable { reason: error.to_string() })?;
		if self.fetched.is_none() && stored.is_some_and(|facts| facts.cover(&services)) {
			return Ok(None);
		}
		let read = StackChainFacts::read_from_nodes(
			services,
			CHAIN_READ_TIMEOUT,
			CHAIN_READ_PAUSES,
			spawner,
		);
		Ok(Some(read.await?))
	}

	/// Stores the copy in `records` if the import fetched it, and gives the
	/// prompt for it.
	async fn store(
		self,
		records: &dyn StackRecords,
		timer: &dyn Timer,
	) -> Result<StackImportPrompt, StackImportError> {
		if let Some(write) = self.fetched {
			let stack_id = self.source.stack_id();
			refresh::store_record(records, &stack_id, write, timer)
				.await
				.map_err(|error| StackImportError::NotStored { reason: error.reason })?;
		}
		Ok(self.prompt)
	}
}

impl BuildConfig {
	/// Imports the stack at `pointer`, which [`Self::imported_pointer`] gave.
	///
	/// This does not read the stack's chains. A native host calls
	/// `import_with_chain_facts`, which does.
	///
	/// `bundled` is the build's own descriptor copy. If `records` holds a usable
	/// copy of the imported stack, the import uses it. If there is no copy the
	/// core can run, or the copy is expired or, on native, lacks a service or
	/// payment asset the host's own features need, the import fetches the
	/// descriptor through `fetcher` and stores it.
	///
	/// The first stored copy pins the stack for as long as the core can run it.
	/// If that copy names a reserved value, or `records` cannot be read and may
	/// hold a pin, the import fails without a fetch.
	///
	/// A refused import stores no record. [`StackImportError`] lists the
	/// reasons, and "Imported stacks" in `RUNTIME.md` has the full rules.
	pub async fn import(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		records: &dyn StackRecords,
		fetcher: &dyn StackFetcher,
	) -> Result<StackImportPrompt, StackImportError> {
		self.import_on(bundled, pointer, records, fetcher, &RealTimer).await
	}

	/// [`Self::import`] that also reads the chains an app needs into `db`.
	///
	/// `StackServices::chain_facts` then has their facts before the core first
	/// runs the stack. Also fails if one of these chains or the payment asset
	/// cannot be read over the descriptor's RPC nodes within 60 seconds, and
	/// then stores nothing. If the descriptor was a stored copy, the import
	/// first fetches it again, and reads the chains once more if it changed.
	///
	/// "Reading the chains during a native import" in `RUNTIME.md` says which
	/// chains these are and when an import reads them again.
	///
	/// # Panics
	///
	/// If `spawner`'s runtime shuts down before the chains are read.
	#[cfg(not(target_arch = "wasm32"))]
	pub async fn import_with_chain_facts(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		db: &Db,
		fetcher: &dyn StackFetcher,
		spawner: Spawner,
	) -> Result<StackImportPrompt, StackImportError> {
		let timer = &RealTimer;
		let find = |fetch| self.find(bundled, pointer.clone(), db, fetcher, timer, fetch);
		let mut found = find(Fetch::IfNeeded).await?;
		let mut facts = found.read_missing_facts(db, spawner.clone()).await;
		let chains_failed = matches!(
			facts,
			Err(StackImportError::Refused { .. } | StackImportError::Unreachable { .. })
		);
		if found.fetched.is_none() && chains_failed {
			let served = find(Fetch::Always).await?;
			if served.source.descriptor() != found.source.descriptor() {
				found = served;
				facts = found.read_missing_facts(db, spawner).await;
			}
		}
		if let Some(facts) = facts? {
			store_facts(&facts, db, timer).await?;
		}
		found.store(db, timer).await
	}

	/// [`Self::import`], waiting on `timer`.
	async fn import_on(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		records: &dyn StackRecords,
		fetcher: &dyn StackFetcher,
		timer: &dyn Timer,
	) -> Result<StackImportPrompt, StackImportError> {
		self.find(bundled, pointer, records, fetcher, timer, Fetch::IfNeeded)
			.await?
			.store(records, timer)
			.await
	}

	/// The copy of the stack at `pointer` that [`Self::import`] settles on.
	async fn find(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		records: &dyn StackRecords,
		fetcher: &dyn StackFetcher,
		timer: &dyn Timer,
		fetch: Fetch,
	) -> Result<FoundStack, StackImportError> {
		let bundled = Stack::bundled(self.pointer(), bundled, self.reserved_values())
			.map_err(|error| StackImportError::Invalid { reason: error.to_string() })?;
		let policy = self.reserved_values().for_imports();
		let stack_id = pointer.stack_id();
		let stored = refresh::read_record(records, &stack_id, timer).await?;
		let open = |record: Option<&[u8]>| {
			let now = refresh::unix_now(&SystemClock);
			StackSource::import(&pointer, record, &policy, self.payment_asset_ids(), now)
		};
		let (source, fetched) = match open(stored.as_deref())? {
			Some(source) if fetch == Fetch::IfNeeded && refuse_unoffered(&source).is_ok() => {
				(source, None)
			},
			Some(mut source) => {
				let newer =
					refresh::fetch_newer_copy(&mut source, fetcher, timer, &SystemClock).await;
				// `source` reports the newer copy only once its record is stored.
				let renewed = open(newer.as_ref().map(|write| write.record.as_slice()))?;
				(renewed.unwrap_or(source), newer)
			},
			None => {
				let (source, first) = refresh::fetch_first_copy(
					pointer.clone(),
					policy.clone(),
					self.payment_asset_ids().clone(),
					fetcher,
					timer,
					&SystemClock,
				)
				.await?;
				(source, Some(first))
			},
		};
		refuse_unoffered(&source)?;
		let prompt = StackImportPrompt::new(&pointer, source.descriptor(), &bundled.tld);
		Ok(FoundStack { source, fetched, prompt })
	}

	/// Opens the stack a host runs in this build, imported or the build's own.
	///
	/// `imported` is the pointer [`Self::imported_pointer`] gave. With one, it
	/// starts and fails as [`Self::open_imported`] does and never reads
	/// `bundled`. Without one, it opens the build's own stack, whose bundled
	/// descriptor copy is `bundled`, as [`StackRefresh::load`] does.
	pub async fn open(
		&self,
		bundled: &[u8],
		imported: Option<Pointer>,
		records: Box<dyn StackRecords>,
	) -> Result<StackRefresh, StackError> {
		if let Some(pointer) = imported {
			return self.open_imported(pointer, records).await;
		}
		StackRefresh::load(
			self.pointer().clone(),
			bundled,
			self.reserved_values().clone(),
			self.payment_asset_ids().clone(),
			records,
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await
	}

	/// Opens the imported stack at `pointer` from the copy in `records`.
	///
	/// [`Self::import`] stored that copy, and it opens as
	/// [`StackRefresh::open_imported`] describes. A stack past its `expiresAt`
	/// still opens, so the person can finish what they were doing or switch.
	pub async fn open_imported(
		&self,
		pointer: Pointer,
		records: Box<dyn StackRecords>,
	) -> Result<StackRefresh, StackError> {
		StackRefresh::open_imported(
			pointer,
			self.reserved_values().clone(),
			self.payment_asset_ids().clone(),
			records,
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await
	}
}

/// Stores `facts` in `db`, waiting on `timer` for at most as long as for the
/// descriptor.
#[cfg(not(target_arch = "wasm32"))]
async fn store_facts(
	facts: &StackChainFacts,
	db: &Db,
	timer: &dyn Timer,
) -> Result<(), StackImportError> {
	use futures::TryFutureExt;
	use truapi::latest::GenericError;

	let write = facts.store(db).map_err(|error| GenericError::from(error.to_string()));
	refresh::within_store_timeout(write, timer)
		.await
		.map_err(|error| StackImportError::NotStored { reason: error.reason })
}

/// The services of `source`, with only the chains an app cannot run without:
/// those the core requires, and those that issue and hold the payment asset.
#[cfg(not(target_arch = "wasm32"))]
fn services_on_needed_chains(source: &StackSource) -> Result<StackServices, StackError> {
	let mut services = source.launch_services()?;
	let run = source.stack().run();
	services.chains.retain(|chain| {
		let is_paid_over =
			|asset: &PaymentAsset| asset.chain == chain.role || asset.issuer_chain == chain.role;
		run.has_chain(chain.genesis_hash) ||
			services.payment_asset.as_ref().is_some_and(is_paid_over)
	});
	Ok(services)
}

/// Refuses a stack a host does not offer: one past its `expiresAt`, and on
/// native one that lacks a service or payment asset the host's own features
/// need.
fn refuse_unoffered(source: &StackSource) -> Result<(), StackImportError> {
	if source.expired() {
		return Err(StackImportError::Expired { renewal: source.renewal_failure() });
	}
	#[cfg(not(target_arch = "wasm32"))]
	source.launch_services()?;
	Ok(())
}

#[cfg(test)]
mod tests;
