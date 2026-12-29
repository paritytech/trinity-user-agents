//! The statement slots this host gives its paired hosts, kept in the core's
//! renewal ledger.

use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{mpsc, oneshot};
use truapi::{
	HostRuntime, PairedHostSlotError, PairedHostSlots, SigningHost, platform::PairedSsoPeer,
};

/// A paired host waiting for its statement slot.
pub struct SlotAllocation {
	/// The host to allocate for.
	pub peer: PairedSsoPeer,
	/// Where the result goes. Dropping it fails the allocation.
	pub answer: oneshot::Sender<Result<(), PairedHostSlotError>>,
}

/// The pairing a session waits on, the only one it allocates a statement slot
/// for.
///
/// The core finishes an approved pairing without its caller, so it can ask for
/// the slot of a pairing the session has left. That request is refused, which
/// makes the core fail the pairing and tell its host.
#[derive(Clone, Default)]
pub struct PairingSlotRequests {
	awaited: Arc<Mutex<Option<AwaitedPairing>>>,
}

struct AwaitedPairing {
	peer: PairedSsoPeer,
	allocations: mpsc::UnboundedSender<SlotAllocation>,
}

impl PairingSlotRequests {
	/// Wait on the pairing of `peer` in place of any earlier pairing. The
	/// session answers what the receiver yields. Dropping the receiver
	/// refuses the rest.
	pub fn await_pairing(&self, peer: PairedSsoPeer) -> mpsc::UnboundedReceiver<SlotAllocation> {
		let (allocations, requested) = mpsc::unbounded_channel();
		*self.awaited.lock().expect("awaited pairing mutex poisoned") =
			Some(AwaitedPairing { peer, allocations });
		requested
	}

	/// Ask the session for the slot of `peer`. `None` when the session does
	/// not wait on the pairing of that host.
	fn request(
		&self,
		peer: PairedSsoPeer,
	) -> Option<oneshot::Receiver<Result<(), PairedHostSlotError>>> {
		let (answer, answered) = oneshot::channel();
		self.awaited
			.lock()
			.expect("awaited pairing mutex poisoned")
			.as_ref()
			.filter(|pairing| pairing.peer == peer)?
			.allocations
			.send(SlotAllocation { peer, answer })
			.ok()?;
		Some(answered)
	}
}

/// Hands each allocation to the session, which owns the signer and may have to
/// move to another one to find a slot, and releases a slot by ending its
/// renewal.
pub struct CliPairedHostSlots {
	runtime: Weak<HostRuntime<SigningHost>>,
	requests: PairingSlotRequests,
}

impl CliPairedHostSlots {
	/// Slots renewed by `runtime`, allocated by the pairing `requests` waits
	/// on.
	pub fn new(runtime: Weak<HostRuntime<SigningHost>>, requests: PairingSlotRequests) -> Self {
		Self { runtime, requests }
	}
}

#[async_trait::async_trait]
impl PairedHostSlots for CliPairedHostSlots {
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError> {
		let not_awaited = || PairedHostSlotError::Failed {
			reason: "the session does not wait for this pairing".to_string(),
		};
		let answered = self.requests.request(peer).ok_or_else(not_awaited)?;
		answered.await.map_err(|_| not_awaited())?
	}

	async fn release(&self, peer: PairedSsoPeer) {
		let Some(runtime) = self.runtime.upgrade() else {
			return;
		};
		if let Err(error) =
			runtime.untrack_statement_renewal_account(&peer.statement_account_id).await
		{
			tracing::warn!(
				reason = %error.reason,
				"the statement slot of a removed paired host is still renewed"
			);
		}
	}
}

#[cfg(test)]
mod tests;
