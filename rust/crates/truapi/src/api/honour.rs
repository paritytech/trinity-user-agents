//! Unified [`Honour`] trait.

use crate::{
	CallContext, CallError, Subscription,
	versioned::honour::{
		HostHonourClearError, HostHonourClearRequest, HostHonourClearResponse,
		HostHonourStatusSubscribeError, HostHonourStatusSubscribeItem,
		HostHonourStatusSubscribeRequest, HostHonourVoteError, HostHonourVoteRequest,
		HostHonourVoteResponse,
	},
	wire, wire_trait,
};

/// Honour votes: one public score per subject that every product reads.
///
/// The host casts and clears votes with the personhood key after the user
/// confirms them on a sheet. The product receives only the status, never a
/// proof or an alias. A paired host forwards the calls to the device with the
/// personhood key. On a host without Honour on its People chain, `vote` and
/// `clear` answer `Unsupported` and `statusSubscribe` reports `None`. A
/// device with the key but without the durable engine answers `Unsupported`
/// to all three, also when a paired host forwards them.
#[wire_trait(id = 27)]
#[async_trait::async_trait]
pub trait Honour: Send + Sync {
	/// Shows the user a sheet for a vote on a subject, and submits the vote
	/// once they confirm.
	///
	/// Returns once the host registers the vote with its durable engine, which
	/// submits it. `statusSubscribe` follows it. A cancel stops the call only
	/// until the user confirms: after that the host still submits the vote,
	/// and `statusSubscribe` reports it.
	///
	/// ```ts
	/// import { asProductId } from "@parity/truapi";
	///
	/// const result = await truapi.honour.vote({
	///   subject: { tag: "DotNs", value: asProductId("chess.dot") },
	///   direction: "Up",
	/// });
	/// assert(result.isOk(), "honour.vote failed:", result);
	/// console.log("vote registered");
	///
	/// const itemVote = await truapi.honour.vote({
	///   subject: { tag: "Item", value: { scope: asProductId("market.dot"), id: "item-8f3a" } },
	///   direction: "Down",
	/// });
	/// console.log("item vote result:", itemVote);
	/// ```
	#[wire(id = 0)]
	async fn vote(
		&self,
		_cx: &CallContext,
		_request: HostHonourVoteRequest,
	) -> Result<HostHonourVoteResponse, CallError<HostHonourVoteError>> {
		Err(CallError::unavailable())
	}

	/// Shows the user a sheet to withdraw their vote on a subject, and submits
	/// the clear once they confirm.
	///
	/// Returns once the host registers the clear with its durable engine.
	/// `statusSubscribe` follows it. As with `vote`, a cancel after the user
	/// confirms does not stop the clear.
	///
	/// ```ts
	/// import { asProductId } from "@parity/truapi";
	///
	/// const result = await truapi.honour.clear({
	///   subject: { tag: "DotNs", value: asProductId("chess.dot") },
	/// });
	/// console.log("clear result:", result);
	/// ```
	#[wire(id = 1)]
	async fn clear(
		&self,
		_cx: &CallContext,
		_request: HostHonourClearRequest,
	) -> Result<HostHonourClearResponse, CallError<HostHonourClearError>> {
		Err(CallError::unavailable())
	}

	/// Follow the latest vote or clear by this product on a subject, started
	/// on the device with the personhood key or on any host paired with it.
	///
	/// Emits the current status first, so a caller that reloads re-attaches,
	/// then each change. Ends after `None`, `Done` or `Failed`, which change
	/// only with a new vote or clear.
	///
	/// ```ts
	/// import { asProductId } from "@parity/truapi";
	/// import { firstValueFrom, from } from "rxjs";
	///
	/// const status = await firstValueFrom(
	///   from(
	///     truapi.honour.statusSubscribe({
	///       request: { subject: { tag: "DotNs", value: asProductId("chess.dot") } },
	///     }),
	///   ),
	/// );
	/// console.log("honour status:", status);
	/// ```
	#[wire(id = 2)]
	async fn status_subscribe(
		&self,
		_cx: &CallContext,
		_request: HostHonourStatusSubscribeRequest,
	) -> Subscription<HostHonourStatusSubscribeItem, CallError<HostHonourStatusSubscribeError>> {
		Subscription::interrupted(CallError::unavailable())
	}
}
