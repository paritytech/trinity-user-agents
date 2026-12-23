//! Importing a stack a person picks from a link, with [`BuildConfig::import`],
//! and opening that stack or the build's own on each start, with
//! [`BuildConfig::open`], under the rules native and web hosts share.

use std::sync::Arc;

use trinity_stack::{Descriptor, Pointer};

use super::{
	BuildConfig, Stack, StackError, StackFetcher, StackRecords, StackRefresh, refresh,
	source::StackSource,
};
use crate::{
	display_text::sanitize_for_display,
	time::{RealTimer, SystemClock, Timer},
};

/// Longest stack name a prompt shows; the rest is dropped.
const MAX_PROMPT_NAME_CHARS: usize = 128;

/// What a host shows a person before it first runs a stack they imported.
/// The host also says the stack is imported, because the name is whatever
/// the descriptor calls itself.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackImportPrompt {
	/// The descriptor's `name`, without control characters, line breaks,
	/// bidirectional overrides or zero width spaces and cut to 128 characters.
	/// Empty when nothing remains.
	pub name: String,
	/// Whether the link carries no key, so whoever serves the descriptor
	/// decides what it says.
	pub unsigned: bool,
	/// Whether the link or any URL the descriptor names is `http` or `ws`, so
	/// it is reached without TLS: chain RPC endpoints, light and full spec
	/// files and services. A fork's source does not count, since it is another
	/// stack's descriptor. A link allows `http` only for a private IP address.
	/// Someone on the same network can then read and change what those URLs
	/// serve. For an unsigned stack that includes the descriptor itself; a
	/// signed descriptor still verifies under the link's key.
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
			name: sanitize_for_display(&descriptor.name, MAX_PROMPT_NAME_CHARS).unwrap_or_default(),
			unsigned: pointer.key().is_none(),
			local_unencrypted: unencrypted(pointer.url().as_str()) ||
				descriptor_urls.any(|url| unencrypted(url)),
			shares_bundled_tld: descriptor.tld == bundled_tld,
		}
	}
}

/// Why an import of a stack failed, so a host can tell the person what to do
/// about it.
#[must_use]
#[derive(Debug, PartialEq, derive_more::Display, derive_more::Error)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Error))]
pub enum StackImportError {
	/// What the host passed is refused, such as the build config or the
	/// bundled copy. Nothing the person can change.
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
	/// The descriptor could not be fetched, and no copy was stored. Trying
	/// again later may work.
	#[display("{reason}")]
	Unreachable {
		/// The host's error, or the limit of the core's that the answer broke.
		reason: String,
	},
	/// The core or the app cannot run the stack: its descriptor breaks a rule
	/// or does not verify under the link's key, it names a reserved value, or
	/// on native it lacks a service the host's own features need. A stored
	/// copy that lacks one is refused only once the core got no newer copy that
	/// names it, as with [`Self::Expired`].
	#[display("{reason}")]
	Refused {
		/// The rule the stack breaks.
		reason: String,
	},
	/// The descriptor is past its `expiresAt`, so the host no longer offers
	/// the stack. When the expired copy is one an earlier import stored, the
	/// core got no renewed one: the server serves none it accepts, or could
	/// not be reached, and then trying again later may work.
	#[display("the stack's descriptor expired")]
	Expired,
	/// The fetched copy could not be stored, or was not stored within half a
	/// minute. After a first import a later start may find no copy to open.
	/// When the copy was to renew one an earlier import stored, the host is
	/// left with that one.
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

/// What an import a host asked for comes to.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackImport {
	/// The host runs the build's own stack, with no prompt: the link names
	/// that stack, or there is no link.
	Bundled,
	/// The stack is imported and a copy of it stored. The host runs it once
	/// the person confirms `prompt`.
	///
	/// Importing a stack again gives the same answer, so the host remembers
	/// which stacks the person confirmed. When they decline one they never
	/// confirmed, the host deletes its storage. When they decline one they
	/// did, the host keeps the storage, which holds what they did on it.
	Imported {
		/// What the host shows before it runs the stack.
		prompt: StackImportPrompt,
	},
}

impl BuildConfig {
	/// Imports the stack at `pointer`, which [`Self::imported_pointer`] gave,
	/// in the build whose bundled descriptor copy is `bundled`.
	///
	/// Starts from the copy `records` holds. When it holds none, or one the
	/// core cannot run that names no reserved value, fetches the descriptor
	/// through `fetcher` and stores it. That copy pins the stack, so an import
	/// that cannot read `records` fails rather than fetch another one. When
	/// this import would refuse the stored copy, it first fetches the
	/// descriptor again, held to that pin, since the publisher may have
	/// renewed the stack. If the import refuses the newer copy too, it fails
	/// with what is wrong with that one. If the fetch brings no newer copy the
	/// pin allows, it fails with what is wrong with the stored copy.
	///
	/// The stack is held to
	/// [`ReservedValuesPolicy::for_imports`](super::ReservedValuesPolicy::for_imports)
	/// of the build's policy and refused past its `expiresAt`. A native import
	/// also refuses a stack that lacks a service the host's own features need,
	/// since the app could not launch on it. A refused import stores no
	/// record.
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
	/// With `imported`, the pointer [`Self::imported_pointer`] gave, it starts
	/// and fails as [`Self::open_imported`] does and never reads `bundled`.
	/// Without one it opens the build's own stack, whose bundled descriptor
	/// copy is `bundled`, as [`StackRefresh::load`] does.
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

	/// Opens the imported stack at `pointer` in this build, from the copy
	/// [`Self::import`] stored in `records`, as
	/// [`StackRefresh::open_imported`] does. A stack past its `expiresAt`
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
