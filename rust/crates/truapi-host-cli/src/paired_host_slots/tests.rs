use std::sync::Weak;
use tokio::sync::mpsc;
use truapi::{PairedHostSlotError, PairedHostSlots, platform::PairedSsoPeer};

use super::{CliPairedHostSlots, SlotAllocation};

const PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [7; 32], encryption_public_key: [8; 32] };
const NEXT_PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [9; 32], encryption_public_key: [8; 32] };

fn slots() -> (CliPairedHostSlots, mpsc::UnboundedReceiver<SlotAllocation>) {
	let slots = CliPairedHostSlots::new(Weak::new());
	let allocations = slots.await_pairing(PEER);
	(slots, allocations)
}

/// Allocating can move the session to another signer, so the core's request
/// has to reach the session and wait for what the session decides.
#[tokio::test]
async fn an_allocation_is_decided_by_the_session() {
	let (slots, mut allocations) = slots();
	let session = async {
		let allocation = allocations.recv().await.expect("the core asked for a slot");
		let _ = allocation.answer.send(Err(PairedHostSlotError::NoFreeSlot));
		allocation.peer
	};

	let (allocated, asked_for) = tokio::join!(slots.allocate(PEER), session);

	assert_eq!((allocated, asked_for), (Err(PairedHostSlotError::NoFreeSlot), PEER));
}

#[tokio::test]
async fn the_core_cannot_allocate_a_slot_without_a_waiting_session() {
	let slots = CliPairedHostSlots::new(Weak::new());
	let before = slots.allocate(PEER).await;
	drop(slots.await_pairing(PEER));
	let after = slots.allocate(PEER).await;

	std::assert_matches!(
		[before, after],
		[Err(PairedHostSlotError::Failed { .. }), Err(PairedHostSlotError::Failed { .. })]
	);
}

/// A delayed request from a previous pairing must not spend the next host's slot.
#[tokio::test]
async fn an_allocation_is_refused_once_the_session_waits_on_another_pairing() {
	let (slots, _left) = slots();
	let mut next_pairing = slots.await_pairing(NEXT_PEER);
	tokio::spawn(async move {
		while let Some(allocation) = next_pairing.recv().await {
			let _ = allocation.answer.send(Ok(()));
		}
	});

	assert_eq!(
		(slots.allocate(PEER).await, slots.allocate(NEXT_PEER).await),
		(
			Err(PairedHostSlotError::Failed {
				reason: "the session does not wait for this pairing".to_string(),
			}),
			Ok(())
		)
	);
}
