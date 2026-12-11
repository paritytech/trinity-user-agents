use core::ptr;
use std::{path::PathBuf, sync::{Arc, Weak}};

use crate::{
	Bytes32, HostRuntime, ProductId, SigningHost, Spawner,
	pocket_cards::{PocketAddError, PocketCardRemoval, PocketCards},
};
use truapi::latest;

use super::super::SigningHostRuntime;
use crate::bindings::{HostRejection, native::{
    NativeBalanceCallbacks, NativeFundingCallbacks, NativePaymentCallbacks, NativeTopUpCallbacks,
    NativeCoreDatabaseError, BalanceCallbackPlatform, FundingCallbackPlatform,
    PaymentCallbackPlatform, TopUpCallbackPlatform, NativePocketObserver, observe_pocket_cards,
}};

/// Persistent Pocket data and funding resume support for a native host.
///
/// This capability shares the core database without owning the host's session or executions.
#[derive(uniffi::Object)]
pub struct HostStorage {
	owner: Weak<HostRuntime<SigningHost>>,
	pocket: PocketCards,
	directory: PathBuf,
	spawner: Spawner,
}

impl HostStorage {
	/// Retain the prepared Pocket collection and its funding resume directory.
	///
	/// All resources belong to the supplied runtime without retaining its session.
	pub fn new(
		owner: Weak<HostRuntime<SigningHost>>,
		pocket: PocketCards,
		directory: PathBuf,
		spawner: Spawner,
	) -> Self {
		Self { owner, pocket, directory, spawner }
	}

	/// Whether these resources were opened for the supplied runtime.
	///
	/// A runtime cannot install another host's Pocket store or funding resume marker.
	pub fn belongs_to(&self, runtime: &HostRuntime<SigningHost>) -> bool {
		self.owner.upgrade().is_some_and(|owner| ptr::eq(owner.as_ref(), runtime))
	}

	/// The collection installed into this host's execution adapters.
	///
	/// Clones retain its subscriptions and pending face writes.
	pub fn pocket(&self) -> &PocketCards {
		&self.pocket
	}
}

#[uniffi::export]
impl HostStorage {
	/// Install funding presentation and resume notifications on the shared runtime.
	///
	/// Returns false for another runtime or when funding was already installed.
	pub fn set_funding_callbacks(&self, runtime: Arc<SigningHostRuntime>, callbacks: Arc<dyn NativeFundingCallbacks>) -> bool {
		if !self.belongs_to(runtime.host.runtime.as_ref()) {
			return false;
		}
		let platform = Arc::new(FundingCallbackPlatform { funding: callbacks, database_directory: self.directory.clone() });
		runtime.host.runtime.set_funding_feed(platform.clone()) && runtime.host.runtime.set_funding_platform(platform)
	}

	/// Follow the Pocket collection: `observer` gets every card now and
	/// after each change, until the subscription is cancelled.
	pub fn observe_pocket_cards(
		&self,
		observer: Arc<dyn NativePocketObserver>,
	) -> Arc<crate::BackgroundTask> {
		observe_pocket_cards(&self.pocket, observer, &self.spawner)
	}

	/// Add a card the user approved, with the face they approved it by. An id
	/// or title a product could not use is refused.
	pub async fn add_pocket_card(
		&self,
		product_id: ProductId,
		card_id: String,
		title: String,
		face: truapi::latest::RendererNode,
	) -> Result<(), PocketAddError> {
		self.pocket.add(product_id, card_id, title, face).await
	}

	/// Remove a card on the user's behalf, unless it is pinned.
	pub async fn remove_pocket_card(
		&self,
		product_id: ProductId,
		card_id: String,
	) -> Result<PocketCardRemoval, NativeCoreDatabaseError> {
		Ok(self.pocket.remove(product_id, card_id).await?)
	}

	/// The newest face kept for one side of a card, if one is.
	pub async fn pocket_card_face(
		&self,
		product_id: ProductId,
		card_id: String,
		side: latest::PocketCardSide,
	) -> Result<Option<truapi::latest::RendererNode>, NativeCoreDatabaseError> {
		Ok(self.pocket.face(product_id, card_id, side).await?)
	}
}

/// Notifications for an installed topup service.
///
/// Retaining this handle lets the host deliver updates to the installed platform adapter.
#[derive(uniffi::Object)]
pub struct TopUpFeed {
	platform: Arc<TopUpCallbackPlatform>,
}

#[uniffi::export]
impl TopUpFeed {
	/// Deliver a status for the product's followed operation.
	///
	/// Invalid product identities are rejected at the foreign boundary.
	pub fn notify_status(&self, product_id: ProductId, id: Bytes32, status: latest::HostPaymentTopUpStatusSubscribeItem) -> Result<(), HostRejection> {
		self.platform.notify_status(product_id, id, status);
		Ok(())
	}
}

/// Notifications for an installed payment service.
///
/// Retaining this handle lets the host deliver updates to the installed platform adapter.
#[derive(uniffi::Object)]
pub struct PaymentFeed {
	platform: Arc<PaymentCallbackPlatform>,
}

#[uniffi::export]
impl PaymentFeed {
	/// Deliver a status for the product's followed operation.
	///
	/// Invalid product identities are rejected at the foreign boundary.
	pub fn notify_status(&self, product_id: ProductId, id: Bytes32, status: latest::HostPaymentStatusSubscribeItem) -> Result<(), HostRejection> {
		self.platform.notify_status(product_id, id, status);
		Ok(())
	}
}

/// Notifications for an installed balance service.
///
/// Retaining this handle lets the host deliver updates to the installed platform adapter.
#[derive(uniffi::Object)]
pub struct BalanceFeed {
	platform: Arc<BalanceCallbackPlatform>,
}

#[uniffi::export]
impl BalanceFeed {
	/// Deliver the user's current spendable balance to active subscriptions.
	pub fn notify_balance(&self, available: u128) {
		self.platform.notify_balance(available);
	}
}

#[uniffi::export]
impl SigningHostRuntime {
	/// Install the host's topup service and return its notification handle.
	///
	/// Returns no handle when this service was already installed.
	pub fn set_top_up_callbacks(&self, callbacks: Arc<dyn NativeTopUpCallbacks>) -> Option<Arc<TopUpFeed>> {
		let platform = Arc::new(TopUpCallbackPlatform::new(callbacks, self.host.spawner.clone()));
		self.host.runtime.set_top_up_platform(platform.clone()).then(|| Arc::new(TopUpFeed { platform }))
	}
	/// Install the host's payment service and return its notification handle.
	///
	/// Returns no handle when this service was already installed.
	pub fn set_payment_callbacks(&self, callbacks: Arc<dyn NativePaymentCallbacks>) -> Option<Arc<PaymentFeed>> {
		let platform = Arc::new(PaymentCallbackPlatform::new(callbacks, self.host.spawner.clone()));
		self.host.runtime.set_payment_platform(platform.clone()).then(|| Arc::new(PaymentFeed { platform }))
	}
	/// Install the host's balance service and return its notification handle.
	///
	/// Returns no handle when this service was already installed.
	pub fn set_balance_callbacks(&self, callbacks: Arc<dyn NativeBalanceCallbacks>) -> Option<Arc<BalanceFeed>> {
		let platform = Arc::new(BalanceCallbackPlatform::new(callbacks, self.host.spawner.clone()));
		self.host.runtime.set_balance_platform(platform.clone()).then(|| Arc::new(BalanceFeed { platform }))
	}
}
