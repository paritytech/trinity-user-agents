//! The Pocket collection as a native host follows it.

use std::sync::Arc;

use futures::StreamExt;

use super::subscription::NativeSubscription;
use crate::{
	Spawner,
	pocket_cards::{PocketCards, PocketEntry},
};

/// Observer implemented by a native host to follow the Pocket collection.
#[uniffi::export(foreign)]
pub trait NativePocketObserver: Send + Sync {
	/// Deliver every card, pinned first, now and after each change.
	fn on_cards(&self, cards: Vec<PocketEntry>);

	/// Report that the collection could not be read. It is delivered again
	/// once a later change reads.
	fn on_error(&self, reason: String);
}

/// Delivers the collection to `observer` until the subscription is cancelled.
pub fn observe_pocket_cards(
	cards: &PocketCards,
	observer: Arc<dyn NativePocketObserver>,
	spawner: &Spawner,
) -> Arc<NativeSubscription> {
	let mut cards = cards.observe();
	spawner.spawn_observation(async move {
		while let Some(item) = cards.next().await {
			match item {
				Ok(cards) => observer.on_cards(cards),
				Err(error) => observer.on_error(error.to_string()),
			}
		}
	})
}
