//! A pairing host's copies of the renewal lists its Account Holder keeps.
//!
//! A renewal list changes only on the Account Holder, which is on another
//! device. The copy answers a product's `list` while that device does not
//! answer, and each list the Account Holder sends replaces it.

use std::{
	collections::{HashMap, HashSet},
	sync::{Arc, Mutex},
};

use parity_scale_codec::{Decode, DecodeAll, Encode};
use truapi::latest::{AutoRenewItem, GenericError};

use crate::{
	host_internal::sso_messages::AutoRenewChange,
	platform::{CoreStorageKey, Platform, ProductId},
};

/// One product's renewal list, as the Account Holder last sent it.
#[derive(Encode, Decode)]
struct ListCopy {
	product_id: ProductId,
	items: Vec<AutoRenewItem>,
}

/// Whose list a copy is of.
#[derive(Clone, PartialEq, Eq, Hash)]
struct ListId {
	/// Root public key of the wallet.
	root_public_key: [u8; 32],
	product_id: ProductId,
}

/// The copies in a host's storage, one stored value per wallet.
pub struct RenewalListCopies {
	platform: Arc<dyn Platform>,
	/// Serializes read-modify-write cycles on the stored copies.
	storage_guard: futures::lock::Mutex<()>,
	/// How many changes this host applied to each list, which tells a read
	/// that began before one of them that its answer lacks the change.
	changes: Mutex<HashMap<ListId, u64>>,
	/// Lists a background read is in progress for.
	refreshing: Mutex<HashSet<ListId>>,
}

/// A read of a list from the Account Holder, taken before its request is sent.
pub struct ListRead {
	list: ListId,
	/// Changes this host had applied to the list when the read began.
	changes: u64,
}

/// A background read of a list, the only one in progress for it until dropped.
pub struct ListRefresh {
	copies: Arc<RenewalListCopies>,
	read: ListRead,
}

impl ListRefresh {
	/// Replace the copy with `items`, the Account Holder's answer.
	pub async fn store(&self, items: Vec<AutoRenewItem>) -> Result<(), GenericError> {
		self.copies.store(&self.read, items).await
	}
}

impl Drop for ListRefresh {
	fn drop(&mut self) {
		self.copies
			.refreshing
			.lock()
			.expect("renewal list refresh mutex poisoned")
			.remove(&self.read.list);
	}
}

impl RenewalListCopies {
	/// Copies kept in `platform`'s storage.
	pub fn new(platform: Arc<dyn Platform>) -> Arc<Self> {
		Arc::new(Self {
			platform,
			storage_guard: futures::lock::Mutex::new(()),
			changes: Mutex::default(),
			refreshing: Mutex::default(),
		})
	}

	/// The copy of `product_id`'s list, when this host has one.
	pub async fn list(
		&self,
		root_public_key: [u8; 32],
		product_id: &ProductId,
	) -> Result<Option<Vec<AutoRenewItem>>, GenericError> {
		Ok(self
			.load(root_public_key)
			.await?
			.into_iter()
			.find(|copy| copy.product_id == *product_id)
			.map(|copy| copy.items))
	}

	/// Start a read of `product_id`'s list from the Account Holder.
	pub fn begin_read(&self, root_public_key: [u8; 32], product_id: &ProductId) -> ListRead {
		let list = ListId { root_public_key, product_id: product_id.clone() };
		let changes = self.change_count(&list);
		ListRead { list, changes }
	}

	/// Start a background read of `product_id`'s list, unless one is in
	/// progress for it.
	pub fn begin_refresh(
		self: &Arc<Self>,
		root_public_key: [u8; 32],
		product_id: &ProductId,
	) -> Option<ListRefresh> {
		let read = self.begin_read(root_public_key, product_id);
		self.refreshing
			.lock()
			.expect("renewal list refresh mutex poisoned")
			.insert(read.list.clone())
			.then(|| ListRefresh { copies: self.clone(), read })
	}

	/// Replace the copy with `items`, the Account Holder's answer to `read`.
	///
	/// An answer to a read that began before this host applied a change to the
	/// list lacks that change, so it is dropped.
	pub async fn store(
		&self,
		read: &ListRead,
		items: Vec<AutoRenewItem>,
	) -> Result<(), GenericError> {
		let _guard = self.storage_guard.lock().await;
		if self.change_count(&read.list) != read.changes {
			return Ok(());
		}
		let ListId { root_public_key, product_id } = &read.list;
		let mut copies = self.load(*root_public_key).await?;
		copies.retain(|copy| copy.product_id != *product_id);
		copies.push(ListCopy { product_id: product_id.clone(), items });
		self.save(*root_public_key, copies).await
	}

	/// Apply a change the Account Holder accepted to the copy of
	/// `product_id`'s list, when this host has one.
	pub async fn apply(
		&self,
		root_public_key: [u8; 32],
		product_id: &ProductId,
		change: &AutoRenewChange,
	) -> Result<(), GenericError> {
		let _guard = self.storage_guard.lock().await;
		*self
			.changes
			.lock()
			.expect("renewal list change mutex poisoned")
			.entry(ListId { root_public_key, product_id: product_id.clone() })
			.or_default() += 1;
		let mut copies = self.load(root_public_key).await?;
		let Some(copy) = copies.iter_mut().find(|copy| copy.product_id == *product_id) else {
			return Ok(());
		};
		copy.items = change.applied_to(&copy.items);
		self.save(root_public_key, copies).await
	}

	fn change_count(&self, list: &ListId) -> u64 {
		self.changes
			.lock()
			.expect("renewal list change mutex poisoned")
			.get(list)
			.copied()
			.unwrap_or_default()
	}

	/// The stored copies of one wallet's lists. Unreadable copies are
	/// discarded, and the Account Holder sends the lists again.
	async fn load(&self, root_public_key: [u8; 32]) -> Result<Vec<ListCopy>, GenericError> {
		let key = CoreStorageKey::RenewalListCopies { root_public_key };
		Ok(match self.platform.read_core_storage(key).await? {
			None => Vec::new(),
			Some(bytes) => Vec::<ListCopy>::decode_all(&mut &bytes[..]).unwrap_or_else(|error| {
				tracing::warn!(%error, "discarding undecodable renewal list copies");
				Vec::new()
			}),
		})
	}

	async fn save(
		&self,
		root_public_key: [u8; 32],
		copies: Vec<ListCopy>,
	) -> Result<(), GenericError> {
		self.platform
			.write_core_storage(
				CoreStorageKey::RenewalListCopies { root_public_key },
				copies.encode(),
			)
			.await
	}
}

#[cfg(test)]
mod tests;
