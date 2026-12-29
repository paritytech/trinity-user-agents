use super::*;

const PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [7; 32], encryption_public_key: [8; 32] };

fn slots() -> (CliPairedHostSlots, mpsc::UnboundedReceiver<SlotAllocation>) {
	let (requests, allocations) = mpsc::unbounded_channel();
	(CliPairedHostSlots::new(Weak::new(), requests), allocations)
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

/// A pairing must not wait forever on a session that will never answer.
#[tokio::test]
async fn an_allocation_fails_once_the_session_is_gone() {
	let stopped = Err(PairedHostSlotError::Failed {
		reason: "the session stopped allocating statement slots".to_string(),
	});
	let (unanswered, mut allocations) = slots();
	let dropping_the_request = async { drop(allocations.recv().await) };
	let (closed, allocations) = slots();
	drop(allocations);

	let (dropped, ()) = tokio::join!(unanswered.allocate(PEER), dropping_the_request);

	assert_eq!([dropped, closed.allocate(PEER).await], [stopped.clone(), stopped]);
}
