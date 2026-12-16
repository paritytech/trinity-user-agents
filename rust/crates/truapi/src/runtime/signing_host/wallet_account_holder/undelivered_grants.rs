//! Grants a product paid for but never received.
//!
//! A registration is recorded here the moment it reaches the chain, and the
//! record is removed once a request that was granted the resource ends with
//! its answer on the way to the product. A request withdrawn or failed
//! before that leaves the record, so the next request for the same product
//! and resource is served from what was already registered and the
//! withdrawal costs the person nothing beyond the one slot.

use std::sync::{Arc, Weak};

use futures::lock::Mutex;
use parity_scale_codec::{Decode, Encode};
use tracing::warn;
use truapi::latest::{AllocatableResource, DerivationIndex};

use super::WalletAccountHolder;
use crate::{
	platform::{CoreStorage, CoreStorageKey, ProductId},
	runtime::authority::AuthoritySession,
};

/// The resource a product is owed, as it was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub enum UndeliveredGrantKind {
	/// A statement-store allowance slot.
	StatementStore,
	/// A Bulletin long-term storage allowance.
	Bulletin,
	/// PGAS on the product account `derivation_index` selects.
	SmartContract {
		/// The funded product account.
		derivation_index: DerivationIndex,
	},
	/// A statement-store allowance on the product account itself.
	ProductStatementStore {
		/// The account that holds the slot.
		derivation_index: DerivationIndex,
	},
}

impl UndeliveredGrantKind {
	/// The kind `resource` is owed as; `None` for a resource that spends
	/// nothing and so is never owed.
	pub fn of(resource: &AllocatableResource) -> Option<Self> {
		match resource {
			AllocatableResource::StatementStoreAllowance => Some(Self::StatementStore),
			AllocatableResource::BulletinAllowance => Some(Self::Bulletin),
			AllocatableResource::SmartContractAllowance(derivation_index) => {
				Some(Self::SmartContract { derivation_index: derivation_index.clone() })
			},
			AllocatableResource::ProductStatementStoreAllowance(derivation_index) => {
				Some(Self::ProductStatementStore { derivation_index: derivation_index.clone() })
			},
			AllocatableResource::AutoSigning => None,
		}
	}
}

/// A grant registered for `product_id` under the wallet rooted at `owner`
/// that no request has received.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct UndeliveredGrant {
	/// Root public key of the wallet whose slot the registration spent.
	pub owner: [u8; 32],
	/// The product the grant belongs to.
	pub product_id: ProductId,
	/// The resource the product is owed.
	pub kind: UndeliveredGrantKind,
}

impl UndeliveredGrant {
	/// The grant `session`'s wallet owes `product_id` for `kind`.
	pub fn new(
		session: &AuthoritySession,
		product_id: ProductId,
		kind: UndeliveredGrantKind,
	) -> Self {
		Self { owner: session.public_key, product_id, kind }
	}
}

/// Locks over the stored set and over the allocations that change it.
#[derive(Default)]
pub struct UndeliveredGrantsState {
	/// Serializes read-modify-write cycles on the stored set, so two
	/// allocations finishing together cannot drop each other's entry.
	lock: Mutex<()>,
	/// One lock per grant being allocated, so an allocation that arrives
	/// while another's registration of the same grant is in flight decides
	/// its policy on what that registration leaves owed, while allocations
	/// of other grants, for another product or resource, run alongside.
	/// Never taken by the renewal loop.
	allocation: std::sync::Mutex<Vec<(UndeliveredGrant, Weak<Mutex<()>>)>>,
}

impl UndeliveredGrantsState {
	/// The lock the allocation of `grant` holds from reading the owed set
	/// until its registration is recorded. Shared with every allocation of
	/// the same grant in flight and dropped with the last of them.
	pub(super) fn allocation_lock(&self, grant: &UndeliveredGrant) -> Arc<Mutex<()>> {
		let mut locks = self.allocation.lock().expect("allocation locks mutex poisoned");
		let mut held = None;
		locks.retain(|(owed, lock)| match lock.upgrade() {
			Some(lock) => {
				if owed == grant {
					held = Some(lock);
				}
				true
			},
			None => false,
		});
		held.unwrap_or_else(|| {
			let lock = Arc::new(Mutex::new(()));
			locks.push((grant.clone(), Arc::downgrade(&lock)));
			lock
		})
	}
}

/// The stored set; an unreadable or undecodable one is empty.
async fn read_grants(storage: &(impl CoreStorage + ?Sized)) -> Vec<UndeliveredGrant> {
	let blob = match storage.read_core_storage(CoreStorageKey::UndeliveredGrants).await {
		Ok(Some(blob)) => blob,
		Ok(None) => return Vec::new(),
		Err(reason) => {
			warn!(%reason, "undelivered grants are unreadable; treating none as owed");
			return Vec::new();
		},
	};
	let mut input = blob.as_slice();
	match Vec::<UndeliveredGrant>::decode(&mut input) {
		Ok(grants) if input.is_empty() => grants,
		Ok(_) => {
			warn!("discarding undelivered grants with trailing bytes");
			Vec::new()
		},
		Err(reason) => {
			warn!(%reason, "discarding undecodable undelivered grants");
			Vec::new()
		},
	}
}

async fn write_grants(storage: &(impl CoreStorage + ?Sized), grants: &[UndeliveredGrant]) {
	let written = if grants.is_empty() {
		storage.clear_core_storage(CoreStorageKey::UndeliveredGrants).await
	} else {
		storage
			.write_core_storage(CoreStorageKey::UndeliveredGrants, grants.encode())
			.await
	};
	if let Err(reason) = written {
		warn!(%reason, "failed to store undelivered grants");
	}
}

impl WalletAccountHolder {
	/// Whether `grant` is owed, so its next request must reuse what was
	/// registered rather than register more.
	pub async fn is_grant_undelivered(&self, grant: &UndeliveredGrant) -> bool {
		let _guard = self.undelivered.lock.lock().await;
		read_grants(self.services.platform.as_ref()).await.contains(grant)
	}

	/// Record that `grant`'s registration reached the chain and no request
	/// has yet carried it to the product.
	pub async fn mark_grant_undelivered(&self, grant: UndeliveredGrant) {
		let _guard = self.undelivered.lock.lock().await;
		let mut grants = read_grants(self.services.platform.as_ref()).await;
		if grants.contains(&grant) {
			return;
		}
		grants.push(grant);
		write_grants(self.services.platform.as_ref(), &grants).await;
	}

	/// Record that `grant` is on its way to the product with the answer of a
	/// request that was not withdrawn.
	pub async fn clear_undelivered_grant(&self, grant: &UndeliveredGrant) {
		let _guard = self.undelivered.lock.lock().await;
		let mut grants = read_grants(self.services.platform.as_ref()).await;
		let before = grants.len();
		grants.retain(|owed| owed != grant);
		if grants.len() != before {
			write_grants(self.services.platform.as_ref(), &grants).await;
		}
	}

	/// Every grant owed to a product, whichever wallet owes it.
	#[cfg(test)]
	pub(crate) async fn undelivered_grants(&self) -> Vec<UndeliveredGrant> {
		let _guard = self.undelivered.lock.lock().await;
		read_grants(self.services.platform.as_ref()).await
	}
}
