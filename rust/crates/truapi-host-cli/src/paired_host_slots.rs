//! The statement slots this host gives its paired hosts, kept in the core's
//! renewal ledger.

use std::sync::{Mutex, Weak};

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

/// The session allocates slots because it may need to switch signers.
///
/// The core can finish an approved pairing after its caller stops waiting.
/// Only the peer the session still waits for may request a slot.
pub struct CliPairedHostSlots {
	runtime: Weak<HostRuntime<SigningHost>>,
	awaited: Mutex<Option<AwaitedPairing>>,
}

struct AwaitedPairing {
	peer: PairedSsoPeer,
	allocations: mpsc::UnboundedSender<SlotAllocation>,
}

impl CliPairedHostSlots {
	/// Manage statement slots in the runtime's renewal ledger.
	///
	/// The runtime owns the allocator, so a weak reference avoids a cycle.
	pub fn new(runtime: Weak<HostRuntime<SigningHost>>) -> Self {
		Self { runtime, awaited: Mutex::new(None) }
	}

	/// Accept slot requests for `peer` while the session waits for it.
	///
	/// Dropping the receiver refuses any pending or later requests.
	///
	/// # Panics
	///
	/// Panics if another thread poisoned the pairing lock.
	pub fn await_pairing(&self, peer: PairedSsoPeer) -> mpsc::UnboundedReceiver<SlotAllocation> {
		let (allocations, requested) = mpsc::unbounded_channel();
		*self.awaited.lock().expect("awaited pairing mutex poisoned") =
			Some(AwaitedPairing { peer, allocations });
		requested
	}
}

#[async_trait::async_trait]
impl PairedHostSlots for CliPairedHostSlots {
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError> {
		let not_awaited = || PairedHostSlotError::Failed {
			reason: "the session does not wait for this pairing".to_string(),
		};
		let (answer, answered) = oneshot::channel();
		{
			let awaited = self.awaited.lock().expect("awaited pairing mutex poisoned");
			let pairing = awaited
				.as_ref()
				.filter(|pairing| pairing.peer == peer)
				.ok_or_else(not_awaited)?;
			pairing
				.allocations
				.send(SlotAllocation { peer, answer })
				.map_err(|_| not_awaited())?;
		}
		if let Ok(result) = answered.await {
			return result;
		}
		if let Some(runtime) = self.runtime.upgrade() &&
			let Ok(hosts) = runtime.paired_hosts().await &&
			!hosts
				.iter()
				.any(|host| host.peer.statement_account_id == peer.statement_account_id)
		{
			self.release(peer).await;
		}
		Err(not_awaited())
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
