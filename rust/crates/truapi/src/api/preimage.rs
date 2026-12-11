//! Unified [`Preimage`] trait.

use crate::{
	CallContext, CallError, Subscription,
	versioned::preimage::{
		PreimageSubmitError, RemotePreimageListError, RemotePreimageListRequest,
		RemotePreimageListResponse, RemotePreimageLookupSubscribeError,
		RemotePreimageLookupSubscribeItem, RemotePreimageLookupSubscribeRequest,
		RemotePreimageSetAutoRenewError, RemotePreimageSetAutoRenewRequest,
		RemotePreimageSetAutoRenewResponse, RemotePreimageStatusError, RemotePreimageStatusRequest,
		RemotePreimageStatusResponse, RemotePreimageSubmitRequest, RemotePreimageSubmitResponse,
	},
	wire, wire_trait,
};

/// Preimage lookup and submission methods.
#[wire_trait(id = 11)]
#[async_trait::async_trait]
pub trait Preimage: Send + Sync {
	/// Subscribe to preimage lookups for a given key.
	///
	/// ```ts
	/// import { firstValueFrom, from } from "rxjs";
	///
	/// // Submit a preimage first so the lookup resolves to a value.
	/// const value = `0x${crypto.getRandomValues(new Uint8Array(4)).toHex()}` as `0x${string}`;
	/// const submitted = await truapi.preimage.submit(value);
	/// assert(submitted.isOk(), "submit failed:", submitted);
	///
	/// const item = await firstValueFrom(
	///   from(truapi.preimage.lookupSubscribe({ request: { key: submitted.value } })),
	/// );
	/// assert(item.value === value, "preimage lookup returned the wrong value:", item);
	/// console.log("preimage lookup received:", item);
	/// ```
	#[wire(id = 0)]
	async fn lookup_subscribe(
		&self,
		_cx: &CallContext,
		_request: RemotePreimageLookupSubscribeRequest,
	) -> Subscription<
		RemotePreimageLookupSubscribeItem,
		CallError<RemotePreimageLookupSubscribeError>,
	> {
		Subscription::interrupted(CallError::unavailable())
	}

	/// Submit a preimage. Returns the preimage key (hash) on success.
	///
	/// Requires the `PreimageSubmit` permission and raises no per-upload
	/// confirmation. `AllowAlways` covers every upload; `AllowOnce` covers a
	/// single upload. Allocating or renewing the Bulletin allowance may still
	/// ask the paired wallet.
	///
	/// ```ts
	/// const value = `0x${crypto.getRandomValues(new Uint8Array(4)).toHex()}` as `0x${string}`;
	/// const result = await truapi.preimage.submit(value);
	/// assert(result.isOk(), "submit failed:", result);
	/// console.log("preimage submitted:", result.value);
	/// ```
	#[wire(id = 1)]
	async fn submit(
		&self,
		_cx: &CallContext,
		_request: RemotePreimageSubmitRequest,
	) -> Result<RemotePreimageSubmitResponse, CallError<PreimageSubmitError>> {
		Err(CallError::unavailable())
	}

	/// Turn auto-renew on or off for data the product stored on Bulletin.
	///
	/// Requires the `PreimageSubmit` permission. The Account Holder keeps the
	/// product's renewal list and submits one prepaid renewal per item in each
	/// retention period, paid from the claims of the product's Bulletin
	/// allowance target. The call claims nothing, submits no transaction and
	/// does not prompt the user.
	///
	/// One request names at most 256 keys, and a renewal list has at most 256
	/// items. The request applies to all of its keys or to none: it fails with
	/// `NoTarget` until the product has a target, with `TargetExceeded` when
	/// the sizes on the list would exceed the target's bytes, with `NotFound`
	/// and the keys Bulletin stores no data under, with `TooManyKeys`, and
	/// with `ListFull`.
	///
	/// ```ts
	/// const value = `0x${crypto.getRandomValues(new Uint8Array(4)).toHex()}` as `0x${string}`;
	/// const submitted = await truapi.preimage.submit(value);
	/// assert(submitted.isOk(), "submit failed:", submitted);
	///
	/// const result = await truapi.preimage.setAutoRenew({ keys: [submitted.value], enabled: true });
	/// // Without a Bulletin allowance target there is no claim to renew from.
	/// const noTarget =
	///   result.isErr() &&
	///   result.error.tag === "Domain" &&
	///   result.error.value.tag === "V1" &&
	///   result.error.value.value.tag === "NoTarget";
	/// assert(result.isOk() || noTarget, "setAutoRenew failed:", result);
	/// console.log("setAutoRenew:", result);
	/// ```
	#[wire(id = 2)]
	async fn set_auto_renew(
		&self,
		_cx: &CallContext,
		_request: RemotePreimageSetAutoRenewRequest,
	) -> Result<RemotePreimageSetAutoRenewResponse, CallError<RemotePreimageSetAutoRenewError>> {
		Err(CallError::unavailable())
	}

	/// Read how long Bulletin stores the data under a key.
	///
	/// Reads Bulletin and needs no permission. `stored_until` is a Bulletin
	/// block, and `prepaid_renewal` tells whether the data is renewed at that
	/// block for one more retention period.
	///
	/// ```ts
	/// const value = `0x${crypto.getRandomValues(new Uint8Array(4)).toHex()}` as `0x${string}`;
	/// const submitted = await truapi.preimage.submit(value);
	/// assert(submitted.isOk(), "submit failed:", submitted);
	///
	/// const status = await truapi.preimage.status({ key: submitted.value });
	/// assert(status.isOk(), "status failed:", status);
	/// assert(status.value.size === 4n, "status reported the wrong size:", status.value);
	/// console.log("stored until Bulletin block:", status.value.storedUntil);
	/// ```
	#[wire(id = 3)]
	async fn status(
		&self,
		_cx: &CallContext,
		_request: RemotePreimageStatusRequest,
	) -> Result<RemotePreimageStatusResponse, CallError<RemotePreimageStatusError>> {
		Err(CallError::unavailable())
	}

	/// List the data for which the product turned auto-renew on.
	///
	/// Needs no permission. The Account Holder keeps the list. A host paired
	/// with an Account Holder on another device answers from its copy of the
	/// list and requests the list again for the next call, so an answer can
	/// lack a change another device made. Without a copy it waits for the
	/// Account Holder.
	///
	/// ```ts
	/// const result = await truapi.preimage.list();
	/// assert(result.isOk(), "list failed:", result);
	/// console.log("renewal list:", result.value.items);
	/// ```
	#[wire(id = 4)]
	async fn list(
		&self,
		_cx: &CallContext,
		_request: RemotePreimageListRequest,
	) -> Result<RemotePreimageListResponse, CallError<RemotePreimageListError>> {
		Err(CallError::unavailable())
	}
}
