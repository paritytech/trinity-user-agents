//! Which scope a product's storage calls reach, and the move of a product's
//! unscoped values into the scope they belong to.

use core::future;
use std::sync::Arc;

use futures::stream::{self, BoxStream};
use truapi::{
	latest::{GenericError, HostLocalStorageChangeItem},
	v01::HostLocalStorageReadError,
};

use crate::{
	host_logic::session::SessionInfo,
	platform::{ProductId, ProductStorageKey, ProductStorageScope},
	runtime::{ProductConnection, RuntimeServices},
};

impl RuntimeServices {
	/// Removes every value `product_id` keeps in product storage: each
	/// wallet's, the signed-out state's, and its unscoped ones that have not
	/// moved yet.
	///
	/// Clears the unscoped values first, so a clear that fails part way never
	/// leaves one to move back into a scope it emptied.
	pub async fn clear_product_storage(
		&self,
		product_id: &ProductId,
	) -> Result<(), HostLocalStorageReadError> {
		let unscoped =
			self.platform.keys(ProductStorageKey::unscoped_owner_prefix(product_id)).await?;
		for key in unscoped {
			self.platform.clear(key).await?;
		}
		self.platform.clear_product(product_id.clone()).await
	}
}

impl ProductConnection {
	/// The key `owner`'s value at `key` is stored under for the wallet signed
	/// in now, or for the signed-out state.
	///
	/// Waits until the core has read the session the host keeps, so a call
	/// made while the host boots reaches the wallet that is signed in. When
	/// `owner` is this product, its unscoped values move first, if they belong
	/// to that scope. Another product's values move only when that product
	/// calls: a host that keeps one store per product would put them in this
	/// product's store. Fails when the move fails, so the product never acts
	/// on storage that is missing them.
	pub async fn product_storage_key(
		&self,
		owner: &ProductId,
		key: String,
	) -> Result<String, HostLocalStorageReadError> {
		self.session_state.restored().await;
		let scope = scope_of(self.session_state.current().as_ref());
		if owner == self.product_id() {
			self.move_unscoped_values(scope).await?;
		}
		Ok(ProductStorageKey::new(owner.clone(), scope, key).encode())
	}

	/// This product's value at `key`, then each change to it, for whichever
	/// wallet is signed in.
	///
	/// Starts once the core has read the session the host keeps. A sign-in,
	/// a sign-out or a switch to another wallet moves the subscription to
	/// that scope's value. Ends with an error when the move of the product's
	/// unscoped values fails, and when the host ends the subscription it is
	/// following.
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

	/// Moves this product's unscoped values into `scope` when they belong to
	/// it, once for every connection of the product. A failed move runs again
	/// on the product's next storage call.
	///
	/// The signed-out state takes them only once the core has confirmed that
	/// nobody is signed in. A host that could not read or hand over the
	/// wallet's session is signed out too, and that wallet's values wait for
	/// it.
	async fn move_unscoped_values(
		&self,
		scope: ProductStorageScope,
	) -> Result<(), HostLocalStorageReadError> {
		if scope == ProductStorageScope::Anonymous && !self.session_state.signed_out_confirmed() {
			return Ok(());
		}
		self.services
			.move_unscoped_storage_once(self.product_id(), scope, || {
				self.adopt_unscoped_values(scope)
			})
			.await
	}

	/// Moves each of the product's unscoped values into `scope`, when those
	/// values belong to it, unless `scope` already holds one under that key,
	/// and clears the unscoped key.
	///
	/// Asks whose the values are only when there are some, so a product with
	/// none never fixes their owner. Each key is written before it is cleared,
	/// so a move cut short leaves the rest to move on the next try and loses
	/// nothing.
	async fn adopt_unscoped_values(
		&self,
		scope: ProductStorageScope,
	) -> Result<(), HostLocalStorageReadError> {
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
		Some(session) => ProductStorageScope::Account(session.public_key),
		None => ProductStorageScope::Anonymous,
	}
}
