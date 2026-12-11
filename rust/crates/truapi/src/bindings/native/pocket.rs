//! The Pocket collection as a native host follows it, and the faces kept from
//! Pocket card renders.

use std::sync::Arc;

use futures::{
	StreamExt,
	channel::mpsc::{UnboundedSender, unbounded},
};
use truapi::latest::{PocketCardSide, ProductRendererRenderItem, RenderContext};

use super::super::{
	product_execution::RendererObserverDecorator, renderer::NativeRendererObserver,
};
use crate::{
	BackgroundTask, ProductIdError, Spawner,
	platform::ProductId,
	pocket_cards::{PinnedPocketCard, PocketCards, PocketEntry},
	time::RealTimer,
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
) -> Arc<BackgroundTask> {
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

/// Keeps rendered Pocket faces in the native card store.
///
/// One decorator can serve every execution sharing this host's Pocket collection.
pub struct PocketRendererObserver {
	cards: PocketCards,
	spawner: Spawner,
}

impl PocketRendererObserver {
	/// Retain the card store and the executor used for pending face writes.
	///
	/// Each decorated render owns its own write stream until observation ends.
	pub fn new(cards: PocketCards, spawner: Spawner) -> Arc<Self> {
		Arc::new(Self { cards, spawner })
	}
}

impl RendererObserverDecorator for PocketRendererObserver {
	fn decorate(
		&self,
		product_id: &ProductId,
		context: &RenderContext,
		observer: Arc<dyn NativeRendererObserver>,
	) -> Arc<dyn NativeRendererObserver> {
		match card_side(context) {
			Some((card_id, side)) => keeping_faces(
				self.cards.clone(),
				product_id.clone(),
				card_id,
				side,
				observer,
				&self.spawner,
			),
			None => observer,
		}
	}
}

/// The card and side a render draws, when it draws one of a Pocket card's faces.
pub fn card_side(context: &RenderContext) -> Option<(String, PocketCardSide)> {
	match context {
		RenderContext::PocketCard { card_id } => Some((card_id.clone(), PocketCardSide::Front)),
		RenderContext::PocketCardBack { card_id } => Some((card_id.clone(), PocketCardSide::Back)),
		_ => None,
	}
}

/// Wraps the observer of one card's render so every face it draws is also
/// kept as the newest on `side`. Keeping stops once the render's observer is
/// dropped, after writing the last face.
pub fn keeping_faces(
	cards: PocketCards,
	product_id: ProductId,
	card_id: String,
	side: PocketCardSide,
	observer: Arc<dyn NativeRendererObserver>,
	spawner: &Spawner,
) -> Arc<dyn NativeRendererObserver> {
	let (faces, drawn) = unbounded();
	let keeper = cards.clone();
	spawner.spawn(async move {
		keeper.keep_faces(product_id, card_id, side, drawn, Arc::new(RealTimer)).await;
	});
	Arc::new(FaceKeepingObserver { observer, faces, cards })
}

struct FaceKeepingObserver {
	observer: Arc<dyn NativeRendererObserver>,
	faces: UnboundedSender<(ProductRendererRenderItem, u64)>,
	cards: PocketCards,
}

impl NativeRendererObserver for FaceKeepingObserver {
	fn on_update(&self, node: ProductRendererRenderItem) {
		self.observer.on_update(node.clone());
		let _ = self.faces.unbounded_send((node, self.cards.next_draw()));
	}

	fn on_complete(&self) {
		self.observer.on_complete();
	}

	fn on_error(&self, reason: String) {
		self.observer.on_error(reason);
	}
}

/// The cards every host pins in the Pocket on the network with
/// `network_suffix`. The runtime pins them itself; a host reads them to draw
/// a pinned card before the runtime lists it.
///
/// Fails when `network_suffix` is not a dotNS TLD.
#[uniffi::export]
pub fn pinned_pocket_cards(
	network_suffix: String,
) -> Result<Vec<PinnedPocketCard>, ProductIdError> {
	PinnedPocketCard::privileged(&network_suffix)
}

#[cfg(test)]
mod tests;
