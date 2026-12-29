//! The statement slots this host gives its paired hosts, kept in the core's
//! renewal ledger.

use std::sync::Weak;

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

/// Hands each allocation to the session, which owns the signer and may have to
/// move to another one to find a slot, and releases a slot by ending its
/// renewal.
pub struct CliPairedHostSlots {
	runtime: Weak<HostRuntime<SigningHost>>,
	allocations: mpsc::UnboundedSender<SlotAllocation>,
}

impl CliPairedHostSlots {
	/// Slots renewed by `runtime`, allocated by whoever reads `allocations`.
	pub fn new(
		runtime: Weak<HostRuntime<SigningHost>>,
		allocations: mpsc::UnboundedSender<SlotAllocation>,
	) -> Self {
		Self { runtime, allocations }
	}
}

#[async_trait::async_trait]
impl PairedHostSlots for CliPairedHostSlots {
	async fn allocate(&self, peer: PairedSsoPeer) -> Result<(), PairedHostSlotError> {
		let session_stopped = || PairedHostSlotError::Failed {
			reason: "the session stopped allocating statement slots".to_string(),
		};
		let (answer, answered) = oneshot::channel();
		self.allocations
			.send(SlotAllocation { peer, answer })
			.map_err(|_| session_stopped())?;
		answered.await.map_err(|_| session_stopped())?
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
