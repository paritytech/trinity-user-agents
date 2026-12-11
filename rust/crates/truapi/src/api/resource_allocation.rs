//! Unified [`ResourceAllocation`] trait.

use crate::{
	CallContext, CallError,
	versioned::resource_allocation::{
		HostRequestResourceAllocationError, HostRequestResourceAllocationRequest,
		HostRequestResourceAllocationResponse, HostResourceAllocationStateError,
		HostResourceAllocationStateRequest, HostResourceAllocationStateResponse,
	},
	wire, wire_trait,
};

/// Resource pre-allocation (allowance management).
#[wire_trait(id = 12)]
#[async_trait::async_trait]
pub trait ResourceAllocation: Send + Sync {
	/// Request the host to pre-allocate one or more resources.
	///
	/// `BulletinAllowance` with `None` requests one allocation. With a target
	/// it requests the bytes and transactions the product needs in each People
	/// period: the user approves a target once, and a request for the active
	/// target claims only what is missing, without a prompt. `Allocated` for a
	/// Bulletin allowance carries the authorization of the product's allowance
	/// account, read once it covers the target.
	///
	/// ```ts
	/// const result = await truapi.resourceAllocation.request({
	///   resources: [
	///     { tag: "StatementStoreAllowance" },
	///     { tag: "BulletinAllowance", value: undefined },
	///     { tag: "SmartContractAllowance", value: { tag: "Index", value: 0 } },
	///     { tag: "AutoSigning" },
	///   ],
	/// });
	/// assert(result.isOk(), "request failed:", result);
	/// assert(result.value.outcomes.length === 4, "missing allocation outcomes:", result.value);
	/// // A decoded outcome is tagged; the type also admits the plain names a caller may send.
	/// const variants = result.value.outcomes.map((outcome) =>
	///   typeof outcome === "string" ? outcome : outcome.tag,
	/// );
	/// // Statement Store and Bulletin back this example's storage APIs.
	/// assert(
	///   variants.slice(0, 2).every((variant) => variant === "Allocated"),
	///   "statement-store or bulletin allowance was not allocated:",
	///   result.value,
	/// );
	/// // Smart-contract allowance and auto-signing are host capabilities:
	/// // unsupported hosts report NotAvailable rather than rejecting the request.
	/// assert(
	///   variants.slice(2).every((variant) => variant !== "Rejected"),
	///   "an optional allocation was rejected:",
	///   result.value,
	/// );
	/// console.log("resource allocation outcomes:", result.value.outcomes);
	/// ```
	#[wire(id = 0)]
	async fn request(
		&self,
		_cx: &CallContext,
		_request: HostRequestResourceAllocationRequest,
	) -> Result<HostRequestResourceAllocationResponse, CallError<HostRequestResourceAllocationError>>
	{
		Err(CallError::unavailable())
	}

	/// Read the state of resources from their chains.
	///
	/// Needs no permission and allocates nothing. For `BulletinAllowance` it
	/// returns the authorization of the product's allowance account on
	/// Bulletin. The host contacts the Account Holder only for what the read
	/// needs, such as the allowance account of a product that did not allocate
	/// on this host.
	///
	/// ```ts
	/// const result = await truapi.resourceAllocation.state({ resources: ["BulletinAllowance"] });
	/// assert(result.isOk(), "state failed:", result);
	/// assert(result.value.states.length === 1, "missing resource state:", result.value);
	/// console.log("Bulletin authorization:", result.value.states[0].value.authorization);
	/// ```
	#[wire(id = 1)]
	async fn state(
		&self,
		_cx: &CallContext,
		_request: HostResourceAllocationStateRequest,
	) -> Result<HostResourceAllocationStateResponse, CallError<HostResourceAllocationStateError>> {
		Err(CallError::unavailable())
	}
}
