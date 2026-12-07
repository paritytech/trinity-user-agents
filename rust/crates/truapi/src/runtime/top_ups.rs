//! Top-ups products start under their own id, followed with
//! `payment.top_up_status_subscribe`.
//!
//! The wallet claims a top-up's coins in one call that returns once the claim
//! settled. A v0.2 top-up returns as soon as the host accepted it, so the
//! claim runs in the background and this registry carries its outcome to
//! whoever follows the id. It is shared by every product runtime of the host,
//! so a product that reloads can follow a top-up it started before.
//!
//! Nothing here outlives the host: after a restart an id is unknown again, and
//! the product starts it anew. The wallet recognises the same coins and answers
//! with the claim it already made.

use std::{collections::HashMap, sync::Mutex};

use futures::channel::mpsc;
use truapi::v01::HostPaymentTopUpStatusSubscribeItem as Status;

/// What a follower learns of one top-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TopUpUpdate {
	/// Where the claim stands.
	Status(Status),
	/// The claim could not run to an outcome; starting it again may.
	Failed(String),
}

impl TopUpUpdate {
	/// Whether nothing follows this update.
	fn is_last(&self) -> bool {
		matches!(
			self,
			Self::Failed(_) |
				Self::Status(
					Status::Claimed { finalized: true } |
						Status::ClaimedPartially { .. } |
						Status::NotClaimed
				)
		)
	}
}

struct Entry {
	latest: TopUpUpdate,
	followers: Vec<mpsc::UnboundedSender<TopUpUpdate>>,
}

/// Top-ups by calling product and id.
#[derive(Default)]
pub(crate) struct TopUps {
	entries: Mutex<HashMap<(String, [u8; 32]), Entry>>,
}

impl TopUps {
	/// Record a new top-up as claiming. `false` when `id` already names one of
	/// `product`'s top-ups that did not fail: the caller answers
	/// `AlreadyExists`, and the product follows that one instead.
	pub(crate) fn begin(&self, product: &str, id: [u8; 32]) -> bool {
		let mut entries = self.entries.lock().expect("top-up registry poisoned");
		let key = (product.to_owned(), id);
		if entries
			.get(&key)
			.is_some_and(|entry| !matches!(entry.latest, TopUpUpdate::Failed(_)))
		{
			return false;
		}
		entries.insert(
			key,
			Entry { latest: TopUpUpdate::Status(Status::Claiming), followers: Vec::new() },
		);
		true
	}

	/// Publish `update` for `product`'s top-up `id` to its followers.
	pub(crate) fn update(&self, product: &str, id: [u8; 32], update: TopUpUpdate) {
		let mut entries = self.entries.lock().expect("top-up registry poisoned");
		let Some(entry) = entries.get_mut(&(product.to_owned(), id)) else {
			return;
		};
		entry
			.followers
			.retain(|follower| follower.unbounded_send(update.clone()).is_ok());
		if update.is_last() {
			// Dropping the senders ends each follower's stream after this update.
			entry.followers.clear();
		}
		entry.latest = update;
	}

	/// Follow `product`'s top-up `id`: its latest update first, then each new
	/// one, ending after the last. `None` when no such top-up exists.
	pub(crate) fn follow(
		&self,
		product: &str,
		id: [u8; 32],
	) -> Option<mpsc::UnboundedReceiver<TopUpUpdate>> {
		let mut entries = self.entries.lock().expect("top-up registry poisoned");
		let entry = entries.get_mut(&(product.to_owned(), id))?;
		let (sender, receiver) = mpsc::unbounded();
		sender.unbounded_send(entry.latest.clone()).expect("the receiver is held here");
		if !entry.latest.is_last() {
			entry.followers.push(sender);
		}
		Some(receiver)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use futures::{StreamExt, executor::block_on};

	const ID: [u8; 32] = [7; 32];

	fn drain(receiver: mpsc::UnboundedReceiver<TopUpUpdate>) -> Vec<TopUpUpdate> {
		block_on(receiver.collect())
	}

	#[test]
	fn a_follower_sees_the_claim_through_to_its_outcome_and_the_stream_ends() {
		let top_ups = TopUps::default();
		assert!(top_ups.begin("shop.dot", ID));
		let follower = top_ups.follow("shop.dot", ID).unwrap();
		top_ups.update("shop.dot", ID, TopUpUpdate::Status(Status::Claimed { finalized: true }));
		assert_eq!(
			drain(follower),
			[Status::Claiming, Status::Claimed { finalized: true }].map(TopUpUpdate::Status)
		);
		// A late follower still reads the outcome.
		assert_eq!(
			drain(top_ups.follow("shop.dot", ID).unwrap()),
			[TopUpUpdate::Status(Status::Claimed { finalized: true })]
		);
	}

	#[test]
	fn an_id_is_taken_until_its_top_up_fails_and_belongs_to_one_product() {
		let top_ups = TopUps::default();
		assert!(top_ups.begin("shop.dot", ID));
		assert!(!top_ups.begin("shop.dot", ID));
		assert!(top_ups.follow("other.dot", ID).is_none());
		assert!(top_ups.begin("other.dot", ID));

		let follower = top_ups.follow("shop.dot", ID).unwrap();
		top_ups.update("shop.dot", ID, TopUpUpdate::Failed("Wallet session is not active".into()));
		assert_eq!(
			drain(follower).last(),
			Some(&TopUpUpdate::Failed("Wallet session is not active".into()))
		);
		assert!(top_ups.begin("shop.dot", ID));
	}
}
