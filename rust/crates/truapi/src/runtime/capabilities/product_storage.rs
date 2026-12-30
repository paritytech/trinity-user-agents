//! Which scope a product's storage calls reach, and the move of a product's
//! unscoped values into the scope they belong to.

use core::future;
use std::sync::Arc;

use futures::stream::{self, BoxStream};
use truapi::latest::{
	GenericError, HostLocalStorageChangeItem, HostLocalStorageClearError,
	HostLocalStorageWriteError,
};

use crate::{
	host_logic::session::SessionInfo,
	platform::{ProductId, ProductStorageKey, ProductStorageScope, ProductValue},
	runtime::{ProductConnection, RuntimeServices},
};

impl RuntimeServices {
	/// Stores `values` as `product_id`'s own in `scope`, keeping any value the
	/// scope already holds under the same key, and returns what the scope then
	/// holds under each of those keys, read back from the host. Storing the
	/// same values again changes nothing. A value the host does not hold
	/// after it was written is an error, so a host whose storage keeps
	/// nothing is not taken for one that stored it.
	pub async fn seed_product_storage(
		&self,
		product_id: &ProductId,
		scope: ProductStorageScope,
		values: Vec<ProductValue>,
	) -> Result<Vec<ProductValue>, HostLocalStorageWriteError> {
		let mut held = Vec::with_capacity(values.len());
		for ProductValue { key, value } in values {
			let stored = ProductStorageKey::new(product_id.clone(), scope, key.clone()).encode();
			if self.platform.read(stored.clone()).await?.is_none() {
				self.platform.write(stored.clone(), value).await?;
			}
			let Some(value) = self.platform.read(stored).await? else {
				return Err(HostLocalStorageWriteError::Unknown {
					reason: "the host does not hold a value it was given to store".to_string(),
				});
			};
			held.push(ProductValue { key, value });
		}
		Ok(held)
	}

	/// The value `product_id` holds under `key` in `scope`, if any.
	pub async fn read_product_storage(
		&self,
		product_id: &ProductId,
		scope: ProductStorageScope,
		key: &str,
	) -> Result<Option<Vec<u8>>, GenericError> {
		let stored = ProductStorageKey::new(product_id.clone(), scope, key.to_string()).encode();
		self.platform
			.read(stored)
			.await
			.map_err(|error| GenericError { reason: error.to_string() })
	}

	/// Removes every value `product_id` keeps in product storage: each
	/// wallet's, the signed-out state's, and its unscoped ones that have not
	/// moved yet.
	///
	/// Clears the unscoped values first, so a clear that fails part way never
	/// leaves one to move back into a scope it emptied.
	pub async fn clear_product_storage(
		&self,
		product_id: &ProductId,
	) -> Result<(), HostLocalStorageClearError> {
		let unscoped =
			self.platform.keys(ProductStorageKey::unscoped_owner_prefix(product_id)).await?;
		for key in unscoped {
			self.platform.clear(key).await?;
		}
		self.platform.clear_product(product_id.clone()).await
	}
}

impl ProductConnection {
	/// The key that `owner`'s value at `key` is stored under for the signed-in
	/// wallet or the signed-out state.
	///
	/// Waits until the core has read the stored session. When `owner` is this
	/// product, first moves its unscoped values in if they belong to that
	/// scope, and fails if the move fails.
	pub async fn product_storage_key(
		&self,
		owner: &ProductId,
		key: String,
	) -> Result<String, HostLocalStorageWriteError> {
		self.session_state.restored().await;
		let scope = scope_of(self.session_state.current().as_ref());
		// Writes land in this product's store, so another product's values
		// wait for that product to call.
		if owner == self.product_id() {
			self.move_unscoped_values(scope).await?;
		}
		Ok(ProductStorageKey::new(owner.clone(), scope, key).encode())
	}

	/// This product's value at `key`, then each change to it, following
	/// sign-ins, sign-outs and wallet switches.
	///
	/// Ends when the host's subscription ends, or with an error when moving
	/// the unscoped values fails.
	pub fn subscribe_own_storage(
		self: &Arc<Self>,
		key: String,
	) -> BoxStream<'static, Result<HostLocalStorageChangeItem, GenericError>> {
		use crate::stream_extensions::StreamExtensions;
		use futures::StreamExt;

		let session_state = self.session_state.clone();
		let restored = async move {
			session_state.restored().await;
			session_state
		};
		let mut followed = None;
		let scopes = stream::once(restored)
			.flat_map(|session_state| {
				session_state
					.subscribe()
					.map(move |_| scope_of(session_state.current().as_ref()))
			})
			.filter(move |scope| future::ready(followed.replace(*scope) != Some(*scope)));
		let connection = self.clone();
		scopes
			.map(move |scope| {
				let connection = connection.clone();
				let key =
					ProductStorageKey::new(connection.product_id().clone(), scope, key.clone());
				stream::once(async move {
					match connection.move_unscoped_values(scope).await {
						Ok(()) => connection.platform.subscribe_storage(key.encode()),
						Err(error) => stream::once(future::ready(Err(GenericError {
							reason: error.to_string(),
						})))
						.boxed(),
					}
				})
				.flatten()
			})
			.switch_latest()
	}

	/// Moves this product's unscoped values into `scope` if they belong to it,
	/// once for all its connections; a failed move runs again on the next
	/// storage call. The signed-out state takes them only once the core has
	/// confirmed nobody is signed in.
	async fn move_unscoped_values(
		&self,
		scope: ProductStorageScope,
	) -> Result<(), HostLocalStorageWriteError> {
		if scope == ProductStorageScope::Anonymous && !self.session_state.signed_out_confirmed() {
			return Ok(());
		}
		self.services
			.move_unscoped_storage_once(self.product_id(), scope, || {
				self.adopt_unscoped_values(scope)
			})
			.await
	}

	/// Moves the product's unscoped values into `scope` if they belong to it,
	/// keeping any value `scope` already holds under the same key. Fixes the
	/// owner only when there are values, and writes each key before clearing
	/// it, so a move cut short loses nothing.
	async fn adopt_unscoped_values(
		&self,
		scope: ProductStorageScope,
	) -> Result<(), HostLocalStorageWriteError> {
		let product_id = self.product_id();
		let prefix = ProductStorageKey::unscoped_owner_prefix(product_id);
		let unscoped: Vec<(String, String)> = self
			.platform
			.keys(prefix.clone())
			.await?
			.into_iter()
			.filter_map(|stored| Some((stored.strip_prefix(&prefix)?.to_string(), stored)))
			.collect();
		if unscoped.is_empty() {
			return Ok(());
		}
		if self.services.unscoped_storage_owner(scope).await? != Some(scope) {
			return Ok(());
		}
		for (key, stored) in unscoped {
			let scoped = ProductStorageKey::new(product_id.clone(), scope, key).encode();
			if let Some(value) = self.platform.read(stored.clone()).await? &&
				self.platform.read(scoped.clone()).await?.is_none()
			{
				self.platform.write(scoped, value).await?;
			}
			self.platform.clear(stored).await?;
		}
		Ok(())
	}
}

/// The scope a product's storage calls reach while `session` is signed in.
fn scope_of(session: Option<&SessionInfo>) -> ProductStorageScope {
	match session {
		Some(session) => session.storage_scope(),
		None => ProductStorageScope::Anonymous,
	}
}
