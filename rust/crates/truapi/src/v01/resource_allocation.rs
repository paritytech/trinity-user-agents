use parity_scale_codec::{Decode, Encode};

use super::account::DerivationIndex;

/// A resource the host can pre-allocate on behalf of the product (RFC 0010).
///
/// For the slot-table allowances (`StatementStoreAllowance`,
/// `BulletinAllowance`, `SmartContractAllowance`), pre-allocation is
/// opportunistic and the host may also fulfil the allowance implicitly on the
/// first submission. `AutoSigning` must be requested explicitly through this
/// call.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum AllocatableResource {
	/// Statement Store slot allowance for the product's own allowance account.
	StatementStoreAllowance,
	/// Bulletin chain slot allowance for the product's own allowance account.
	BulletinAllowance,
	/// Pre-warmed PGAS balance for the product account selected by this
	/// derivation index.
	SmartContractAllowance(DerivationIndex),
	/// Permission to sign on the product's behalf without per-call user prompts.
	AutoSigning,
}

/// Outcome of allocating a single resource (RFC 0010).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum AllocationOutcome {
	/// Resource is now available for use.
	Allocated,
	/// User or host refused the allocation.
	Rejected,
	/// Host cannot provide this resource on the current chain or environment.
	NotAvailable,
}

/// Batched resource pre-allocation request (RFC 0010).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostRequestResourceAllocationRequest {
	/// Resources to allocate.
	pub resources: Vec<AllocatableResource>,
}

/// Per-resource outcomes for a batched allocation request (RFC 0010).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostRequestResourceAllocationResponse {
	/// Per-resource allocation outcomes, in the same order as the request.
	pub outcomes: Vec<AllocationOutcome>,
}

/// An amount of Bulletin storage: bytes and transactions.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Record))]
pub struct BulletinAmount {
	/// Bytes of data.
	pub bytes: u64,
	/// Transactions, one per submission or prepaid renewal.
	pub transactions: u32,
}

/// The authorization of a product's allowance account on Bulletin.
///
/// Long-term storage claims on the People chain create it and add to its caps.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct BulletinAuthorization {
	/// Bulletin block at which the authorization expires.
	pub expires_at: u32,
	/// What the claims granted, in whole claims.
	pub caps: BulletinAmount,
	/// Bytes that submissions used.
	pub stored_bytes: u64,
	/// Bytes that prepaid renewals used. Bulletin rejects a prepaid renewal
	/// when `renewed_bytes` plus the size of the data exceeds `caps.bytes`.
	pub renewed_bytes: u64,
	/// Transactions that submissions and prepaid renewals used.
	pub transactions: u32,
}

/// What Bulletin stores for a product's allowance account.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct BulletinState {
	/// The account's authorization. `None` when the account has no
	/// authorization that has not expired.
	pub authorization: Option<BulletinAuthorization>,
}

impl BulletinState {
	/// Whether the state covers `target`: the authorization has caps of at
	/// least the target's bytes and transactions.
	///
	/// A target of zero asks for nothing, so every state covers it.
	pub fn covers(&self, target: &BulletinAmount) -> bool {
		if target.bytes == 0 && target.transactions == 0 {
			return true;
		}
		self.authorization.as_ref().is_some_and(|authorization| {
			authorization.caps.bytes >= target.bytes &&
				authorization.caps.transactions >= target.transactions
		})
	}
}

/// A resource whose state [`crate::api::ResourceAllocation::state`] reads.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ResourceKind {
	/// The Bulletin allowance of the product's own allowance account.
	BulletinAllowance,
}

/// The state of one resource, read from its chain.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ResourceState {
	/// The Bulletin allowance of the product's own allowance account.
	BulletinAllowance(BulletinState),
}

/// Request for the state of resources, read from their chains.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostResourceAllocationStateRequest {
	/// Resources to read.
	pub resources: Vec<ResourceKind>,
}

/// The state of each requested resource.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub struct HostResourceAllocationStateResponse {
	/// One state per requested resource, in the same order as the request.
	pub states: Vec<ResourceState>,
}

/// Error from [`crate::api::ResourceAllocation::request`] and
/// [`crate::api::ResourceAllocation::state`].
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum ResourceAllocationError {
	/// Catch-all.
	Unknown {
		/// Human-readable failure reason.
		reason: String,
	},
}
