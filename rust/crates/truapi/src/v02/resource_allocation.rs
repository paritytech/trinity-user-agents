use parity_scale_codec::{Decode, Encode};

use crate::v01::{BulletinAmount, BulletinState, DerivationIndex};

/// A resource the host can pre-allocate on behalf of the product (RFC 0010).
///
/// For the slot-table allowances (`StatementStoreAllowance`,
/// `BulletinAllowance`, `SmartContractAllowance`), pre-allocation is
/// opportunistic and the host may also fulfil the allowance implicitly on the
/// first submission. `AutoSigning` must be requested explicitly through this
/// call.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
#[cfg_attr(not(target_arch = "wasm32"), derive(uniffi::Enum))]
pub enum AllocatableResource {
	/// Statement Store slot allowance for the product's own allowance account.
	StatementStoreAllowance,
	/// Bulletin allowance for the product's own allowance account.
	///
	/// `None` requests one allocation. `Some` requests a target: the bytes
	/// and transactions the product needs in each People period, which the
	/// Account Holder claims without a further prompt once the person
	/// approved them. A target of zero stops those claims.
	BulletinAllowance(Option<BulletinAmount>),
	/// Pre-warmed PGAS balance for the product account selected by this
	/// derivation index.
	SmartContractAllowance(DerivationIndex),
	/// Permission to sign on the product's behalf without per-call user prompts.
	AutoSigning,
}

/// The data of an allocated resource, one variant per [`AllocatableResource`]
/// variant.
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum AllocatedResource {
	/// Statement Store slot allowance.
	StatementStoreAllowance,
	/// Bulletin allowance, with what Bulletin stores for the allowance account
	/// after the allocation.
	BulletinAllowance(BulletinState),
	/// Pre-warmed PGAS balance.
	SmartContractAllowance,
	/// Permission to sign without per-call user prompts.
	AutoSigning,
}

/// Outcome of allocating a single resource (RFC 0010).
#[derive(Debug, Clone, PartialEq, Eq, Encode, Decode)]
pub enum AllocationOutcome {
	/// Resource is now available for use.
	Allocated(AllocatedResource),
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
