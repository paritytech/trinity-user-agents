//! The chats every host places itself.

#![allow(deprecated)]

use crate::{
	PrivilegedProductEntry, PrivilegedProductUsage,
	platform::{ProductId, ProductIdError},
};

/// A chat with a privileged product that every host lists from the first
/// run, with no add, install or discover step, and that nobody can leave.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct HostPlacedChat {
	/// Product the chat is with.
	pub product_id: ProductId,
	/// Room the product registers for the chat. No host can check it, so a
	/// product that registers another room gets that chat beside an empty one.
	pub room_id: String,
	/// Name shown until the product's manifest supplies its own.
	pub name: String,
}

impl HostPlacedChat {
	/// The chats every host places on the network with `network_suffix`: the
	/// `Chat` usages of the privileged products.
	///
	/// Fails when `network_suffix` is not a dotNS TLD.
	pub fn all(network_suffix: &str) -> Result<Vec<Self>, ProductIdError> {
		let mut chats = Vec::new();
		for entry in PrivilegedProductEntry::all(network_suffix)? {
			for usage in entry.usages {
				if let PrivilegedProductUsage::Chat { chat } = usage {
					chats.push(Self {
						product_id: entry.product_id.clone(),
						room_id: chat.room_id,
						name: chat.name,
					});
				}
			}
		}
		Ok(chats)
	}
}

/// The chats every host places on the network with `network_suffix`.
///
/// Fails when `network_suffix` is not a dotNS TLD.
#[deprecated(note = "read the `Chat` usages of `Stack::privileged_products`")]
#[uniffi::export]
pub fn host_placed_chats(network_suffix: String) -> Result<Vec<HostPlacedChat>, ProductIdError> {
	HostPlacedChat::all(&network_suffix)
}

#[cfg(test)]
mod tests;
