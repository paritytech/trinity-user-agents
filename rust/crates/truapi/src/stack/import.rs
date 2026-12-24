//! The rules native and web hosts share for a stack a person picks from a link.
//!
//! [`BuildConfig::import`] imports the stack, and [`BuildConfig::open`] opens
//! it, or the build's own, on each start.

use std::sync::Arc;

use trinity_stack::{Descriptor, Pointer};

use super::{
	BuildConfig, Stack, StackError, StackFetcher, StackRecords, StackRefresh, refresh,
	source::StackSource,
};
use crate::{
	display_text,
	time::{RealTimer, SystemClock, Timer},
};

/// Longest stack name a prompt shows; the rest is dropped.
const MAX_PROMPT_NAME_CHARS: usize = 128;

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
	/// Whether the link or a URL the descriptor names is `http` or `ws`, so it
	/// is reached without TLS.
	///
	/// Someone on the same network can then read and change what that URL
	/// serves. For an unsigned stack that includes the descriptor itself. A
	/// signed one still has to verify under the link's key.
	///
	/// The descriptor's URLs are its chains' RPC endpoints and spec files, and
	/// its services. A fork's source does not count, since it is another
	/// stack's descriptor. A link allows `http` only for a private IP address.
	pub local_unencrypted: bool,
	/// Whether the stack uses the TLD of the stack the build ships. Accounts
	/// derive from the seed and the TLD, so it then sees the same accounts.
	pub shares_bundled_tld: bool,
}

impl StackImportPrompt {
	/// The prompt for the stack at `pointer` whose descriptor is `descriptor`,
	/// in a build whose own stack has the TLD `bundled_tld`.
	fn new(pointer: &Pointer, descriptor: &Descriptor, bundled_tld: &str) -> Self {
		let unencrypted = |url: &str| {
			url.split_once("://").is_some_and(|(scheme, _)| {
				scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("ws")
			})
		};
		let chain_urls = descriptor.chains.iter().flat_map(|chain| {
			let specs = [&chain.light_spec, &chain.full_spec];
			chain.rpc.iter().chain(specs.into_iter().flatten().map(|spec| &spec.url))
		});
		let service_urls = descriptor.services.iter().flat_map(|service| &service.urls);
		let mut descriptor_urls = chain_urls.chain(service_urls);
		Self {
			name: display_text::sanitize_for_display(&descriptor.name, MAX_PROMPT_NAME_CHARS)
				.unwrap_or_default(),
			unsigned: pointer.key().is_none(),
			local_unencrypted: unencrypted(pointer.url().as_str()) ||
				descriptor_urls.any(|url| unencrypted(url)),
			shares_bundled_tld: descriptor.tld == bundled_tld,
		}
	}
}

/// Why an import failed, so a host can tell the person what to do about it.
#[must_use]
#[derive(Debug, PartialEq, derive_more::Display, derive_more::Error)]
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
	/// be fetched. Trying again later may work.
	#[display("{reason}")]
	Unreachable {
		/// The host's error, or the limit of the core's that the answer broke.
		reason: String,
	},
	/// The core or the app cannot run the stack. Its descriptor breaks a rule,
	/// does not verify under the link's key or names a reserved value, or on
	/// native it lacks a service the host's own features need. A stored copy
	/// that lacks one is refused only when the core got no newer copy that
	/// names it.
	#[display("{reason}")]
	Refused {
		/// The rule the stack breaks.
		reason: String,
	},
	/// The descriptor is past its `expiresAt`, so the host no longer offers the
	/// stack. When an earlier import stored the expired copy, the core also
	/// asked for a renewed one and got none it accepts. If the server could not
	/// be reached, trying again later may work.
	#[display("the stack's descriptor expired")]
	Expired,
	/// The fetched copy could not be stored, or was not stored within half a
	/// minute. If this was the stack's first import, a later start may find no
	/// copy to open. If it was meant to renew a copy from an earlier import,
	/// the older copy still opens.
	#[display("the stack's descriptor could not be stored: {reason}")]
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

impl From<StackError> for StackImportError {
	fn from(error: StackError) -> Self {
		let reason = error.to_string();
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

/// The outcome of an import.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackImport {
	/// The link names the build's own stack, or there is no link. The host runs
	/// that stack, with no prompt.
	Bundled,
	/// A copy of the stack is stored. The host runs it once the person confirms
	/// `prompt`.
	///
	/// Importing a stack again gives the same answer, so the host remembers
	/// which stacks the person confirmed. If they decline a stack they never
	/// confirmed, the host deletes its storage. If they had confirmed it
	/// before, the host keeps the storage, which holds what they did on that
	/// stack.
	Imported {
		/// What the host shows before it runs the stack.
		prompt: StackImportPrompt,
	},
}

impl BuildConfig {
	/// Imports the stack at `pointer`, which [`Self::imported_pointer`] gave.
	///
	/// `bundled` is the build's bundled descriptor copy. The import depends on
	/// the copy `records` holds:
	///
	/// - A copy that names a reserved value fails the import without a fetch, since the first copy
	///   pins the stack.
	/// - With no copy, or one the core cannot run for another reason, it fetches the descriptor
	///   through `fetcher` and stores it. That copy pins the stack.
	/// - For a copy that is expired or, on native, lacks a service, it fetches the descriptor
	///   again, held to that pin, since the publisher may have renewed the stack. If the newer copy
	///   is also expired or lacks a service, the import fails with that copy's error. If the fetch
	///   brings no newer copy the core accepts, it fails with the stored copy's error.
	/// - Any other copy is used as it is.
	///
	/// The import refuses a stack past its `expiresAt` and holds it to
	/// [`ReservedValuesPolicy::for_imports`](super::ReservedValuesPolicy::for_imports)
	/// of the build's policy. A native import also refuses a stack that lacks a
	/// service the host's own features need, since the app could not launch on
	/// it. A refused import stores no record. When `records` cannot be read,
	/// the import fails without a fetch, since it may hold the copy that pinned
	/// the stack.
	pub async fn import(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		records: &dyn StackRecords,
		fetcher: &dyn StackFetcher,
	) -> Result<StackImportPrompt, StackImportError> {
		self.import_on(bundled, pointer, records, fetcher, &RealTimer).await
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
		let bundled = Stack::bundled(self.pointer(), bundled, self.reserved_values())
			.map_err(|error| StackImportError::Invalid { reason: error.to_string() })?;
		let policy = self.reserved_values().for_imports();
		let stack_id = pointer.stack_id();
		let stored = refresh::read_record(records, &stack_id, timer).await?;
		let now = refresh::unix_now(&SystemClock);
		let import_stored = |record: Option<&[u8]>| {
			StackSource::import(&pointer, record, &policy, self.app_ids(), now)
		};
		let (source, fetched) = match import_stored(stored.as_deref())? {
			Some(source) if refuse_unoffered(&source).is_ok() => (source, None),
			Some(mut source) => {
				let newer =
					refresh::fetch_newer_copy(&mut source, fetcher, timer, &SystemClock).await;
				let renewed = match &newer {
					Some((record, _)) => import_stored(Some(record))?,
					None => None,
				};
				(renewed.unwrap_or(source), newer)
			},
			None => {
				let (source, record) = refresh::fetch_first_copy(
					pointer.clone(),
					policy.clone(),
					self.app_ids().clone(),
					fetcher,
					timer,
					&SystemClock,
				)
				.await?;
				let check = source.replace_check(&record);
				(source, Some((record, check)))
			},
		};
		refuse_unoffered(&source)?;
		if let Some((record, check)) = fetched {
			let write = records.write_stack_record(&stack_id, record, check);
			refresh::within_store_timeout(write, timer)
				.await
				.map_err(|reason| StackImportError::NotStored { reason })?;
		}
		Ok(StackImportPrompt::new(&pointer, source.descriptor(), &bundled.tld))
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
			self.app_ids().clone(),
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
			self.reserved_values().for_imports(),
			self.app_ids().clone(),
			records,
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await
	}
}

/// Refuses a stack a host does not offer: one past its `expiresAt`, and on
/// native one that lacks a service the host's own features need.
fn refuse_unoffered(source: &StackSource) -> Result<(), StackImportError> {
	if source.status().expired {
		return Err(StackImportError::Expired);
	}
	#[cfg(not(target_arch = "wasm32"))]
	source.launch_services()?;
	Ok(())
}

#[cfg(test)]
mod tests;
