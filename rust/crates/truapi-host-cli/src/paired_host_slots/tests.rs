use super::*;

const PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [7; 32], encryption_public_key: [8; 32] };
const NEXT_PEER: PairedSsoPeer =
	PairedSsoPeer { statement_account_id: [9; 32], encryption_public_key: [8; 32] };

fn slots() -> (CliPairedHostSlots, mpsc::UnboundedReceiver<SlotAllocation>) {
	let requests = PairingSlotRequests::default();
	let allocations = requests.await_pairing(PEER);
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

/// The core finishes a pairing the user approved even when the session has
/// stopped waiting for it. It must then be refused its slot, or it would hold
/// every later pairing off while it waits for an answer nobody gives.
#[tokio::test]
async fn an_allocation_is_refused_once_the_session_stops_waiting_for_its_pairing() {
	let refused = Err(PairedHostSlotError::Failed {
		reason: "the session does not wait for this pairing".to_string(),
	});
	let (unanswered, mut allocations) = slots();
	let dropping_the_request = async { drop(allocations.recv().await) };
	let (stopped_waiting, allocations) = slots();
	drop(allocations);
	let never_waited = CliPairedHostSlots::new(Weak::new(), PairingSlotRequests::default());

	let (dropped, ()) = tokio::join!(unanswered.allocate(PEER), dropping_the_request);

	assert_eq!(
		[dropped, stopped_waiting.allocate(PEER).await, never_waited.allocate(PEER).await],
		[refused.clone(), refused.clone(), refused]
	);
}

/// A pairing the session left can ask for its slot after the session has
/// moved on to another host. The pairing the session now waits on must not
/// answer it: the host the session left would pair after all, and a slot it
/// was refused would be reported as the failure of the other pairing.
#[tokio::test]
async fn an_allocation_is_refused_once_the_session_waits_on_another_pairing() {
	let requests = PairingSlotRequests::default();
	let _left = requests.await_pairing(PEER);
	let mut next_pairing = requests.await_pairing(NEXT_PEER);
	tokio::spawn(async move {
		while let Some(allocation) = next_pairing.recv().await {
			let _ = allocation.answer.send(Ok(()));
		}
	});
	let slots = CliPairedHostSlots::new(Weak::new(), requests);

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
