//! The contact picker and the handles it hands out.
//!
//! A product never reads the accounts of the contact list. It opens the host's
//! picker, the host draws an overlay from its own chat contacts, and the core
//! turns the one person the user selected into a handle. Only the game
//! product, Jollity, reads the usernames of the contacts.
//!
//! The handle is **per product**: one contact yields a different value in each
//! product, so two products cannot join their users' contacts on it. Within a
//! product it is stable on every host of this user, because the key comes from
//! the session's root entropy source, which the wallet supplies alike to each
//! host, and from the product's id. The id is the full one the host runs the
//! product under, network suffix or localhost port included, so the same
//! product on another network or port is a different product here, as it is
//! for its accounts.
//!
//! No product can reach the root entropy source, so the mapping cannot be
//! recovered by hashing candidate accounts.

use parity_scale_codec::Encode;

use crate::{host_logic::keyed_hash, product_id::ProductId};

/// Domain separator for the user's handle key.
///
/// The user's handle key only ever hashes product ids, and only product
/// handle keys mint handles, so a product handle key cannot equal a handle:
/// no handle is minted under the key a product id is hashed with.
pub const CONTACT_HANDLE_CONTEXT: &[u8] = b"truapi-contact-handle-key/user";

/// Domain-separate the session's root entropy source into the user's handle
/// key, so it cannot collide with another key derived from the same source.
/// Never used to mint: only [`product_handle_key`] reads it.
pub fn user_handle_key(root_entropy_source: &[u8; 32]) -> [u8; 32] {
	keyed_hash::blake2b_256_keyed(root_entropy_source, CONTACT_HANDLE_CONTEXT)
}

/// Scope the user's handle key to one product, so the same contact hashes to an
/// unrelated handle in every other product.
pub fn product_handle_key(user_handle_key: &[u8; 32], product_id: &ProductId) -> [u8; 32] {
	keyed_hash::blake2b_256_keyed(product_id.as_str().as_bytes(), user_handle_key)
}

/// The handle one contact is known by in one product, on every host of this
/// user.
///
/// `handle_key` is the product-scoped key from `product_handle_key`. It comes
/// from the session's root entropy source, which both host roles hold and no
/// product can reach. That is what makes this a real obfuscation rather than an
/// encoding: an adversary cannot recover the mapping by hashing candidate
/// accounts, because People-chain accounts are enumerable but the key is not
/// guessable.
pub fn contact_handle(handle_key: &[u8; 32], account: &[u8; 32]) -> [u8; 32] {
	keyed_hash::blake2b_256_keyed(&account.encode(), handle_key)
}

/// One product's handle key: mints the handles that product holds.
///
/// Derived from the session's root entropy source, which both host roles hold
/// and no product can reach, and always for one product, so no handle exists
/// that two products share.
pub struct ContactHandleKey {
	bytes: [u8; 32],
}

impl ContactHandleKey {
	/// The handle key of `product_id` under the session's root entropy source.
	pub fn from_root_entropy_source(root_entropy_source: &[u8; 32], product_id: &ProductId) -> Self {
		Self { bytes: product_handle_key(&user_handle_key(root_entropy_source), product_id) }
	}

	/// The handle this product knows `account` by.
	pub fn mint(&self, account: &[u8; 32]) -> [u8; 32] {
		contact_handle(&self.bytes, account)
	}

	/// The host lookup for the accounts `handles` name.
	///
	/// It carries this key, which the host needs to look the handles up.
	pub fn lookup(&self, handles: Vec<[u8; 32]>) -> crate::platform::HostContactLookup {
		crate::platform::HostContactLookup { handle_key: self.bytes, handles }
	}

	/// Whether `account` is the one `handle` names.
	///
	/// Run on every account a host returns, so a host that answers with the
	/// wrong contact, or with anyone at all for a made-up handle, is refused
	/// rather than trusted: resolution is the host's lookup, but the check
	/// stays in the core.
	pub fn matches(&self, handle: &[u8; 32], account: &[u8; 32]) -> bool {
		&self.mint(account) == handle
	}
}

#[cfg(test)]
mod tests;
