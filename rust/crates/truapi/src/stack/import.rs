//! Importing a stack a person picks from a link, and opening it again on
//! later starts, as [`BuildConfig::import`] and [`BuildConfig::open_imported`].
//! The build's policy for imported stacks lives here, so native and web hosts
//! run them under the same rules. A native host also refuses a stack its app
//! could not launch on, through the `accept` check it passes.

use std::sync::Arc;

use trinity_stack::{Descriptor, Pointer};

use super::{BuildConfig, Stack, StackError, StackFetcher, StackRecords, StackRefresh};
use crate::time::{RealTimer, SystemClock};

/// What a host shows a person before it first runs a stack they imported.
/// The host also says the stack is imported, because the name is whatever
/// the descriptor calls itself.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct StackImportPrompt {
	/// The descriptor's `name`.
	pub name: String,
	/// Whether the link carries no key, so whoever serves the descriptor
	/// decides what it says.
	pub unsigned: bool,
	/// Whether the descriptor's URL is `http`, which a link allows only for a
	/// private IP address, or a chain of the descriptor lists a `ws` RPC
	/// endpoint. Someone on the same network could then serve another stack.
	pub local_unencrypted: bool,
	/// Whether the stack uses the TLD of the stack the build ships. Accounts
	/// derive from the seed and the TLD, so it then sees the same accounts.
	pub shares_bundled_tld: bool,
}

impl StackImportPrompt {
	/// The prompt for the stack at `pointer` whose descriptor is `descriptor`,
	/// in a build whose own stack has the TLD `bundled_tld`.
	pub fn new(pointer: &Pointer, descriptor: &Descriptor, bundled_tld: &str) -> Self {
		let ws_rpc =
			|url: &String| url.get(..5).is_some_and(|scheme| scheme.eq_ignore_ascii_case("ws://"));
		let rpc_unencrypted = descriptor.chains.iter().any(|chain| chain.rpc.iter().any(ws_rpc));
		Self {
			name: descriptor.name.clone(),
			unsigned: pointer.key().is_none(),
			local_unencrypted: pointer.url().scheme() == "http" || rpc_unencrypted,
			shares_bundled_tld: descriptor.tld == bundled_tld,
		}
	}
}

/// What an import a host asked for comes to.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum StackImport {
	/// The link names the build's own stack, which opens as the bundled one
	/// with no prompt. The host runs it without the link.
	Bundled,
	/// The stack is imported and its first copy stored. The host runs it
	/// once the person confirms `prompt`.
	Imported {
		/// What the host shows before it runs the stack.
		prompt: StackImportPrompt,
	},
}

impl BuildConfig {
	/// Imports the stack at `pointer`, which [`Self::imported_pointer`] gave
	/// for a link, in this build, whose bundled copy is `bundled`.
	///
	/// Starts from the copy `records` holds, or else fetches the descriptor
	/// through `fetcher`, as [`StackRefresh::import`] does, under
	/// [`ReservedValuesPolicy::for_imports`](super::ReservedValuesPolicy::for_imports)
	/// of the build's policy. `accept` judges the stack before a fetched copy
	/// is stored, so a refused import stores nothing.
	///
	/// Fails when the bundled copy is refused, and as [`StackRefresh::import`]
	/// does.
	pub async fn import(
		&self,
		bundled: &[u8],
		pointer: Pointer,
		records: Box<dyn StackRecords>,
		fetcher: &dyn StackFetcher,
		accept: &(dyn Fn(&StackRefresh) -> Result<(), StackError> + Sync),
	) -> Result<StackImportPrompt, StackError> {
		let bundled_tld = Stack::bundled(self.pointer(), bundled, self.reserved_values())?.tld;
		let refresh = StackRefresh::import(
			pointer.clone(),
			self.reserved_values().for_imports(),
			records,
			fetcher,
			accept,
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await?;
		Ok(StackImportPrompt::new(&pointer, &refresh.descriptor(), &bundled_tld))
	}

	/// Opens the imported stack at `pointer` in this build, from the copy
	/// [`Self::import`] stored in `records`, as
	/// [`StackRefresh::open_imported`] does.
	pub async fn open_imported(
		&self,
		pointer: Pointer,
		records: Box<dyn StackRecords>,
	) -> Result<StackRefresh, StackError> {
		StackRefresh::open_imported(
			pointer,
			self.reserved_values().for_imports(),
			records,
			Arc::new(RealTimer),
			Box::new(SystemClock),
		)
		.await
	}
}

#[cfg(test)]
mod tests;
