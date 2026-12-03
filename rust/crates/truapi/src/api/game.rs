//! Unified [`Game`] trait.

use crate::{
	CallContext, CallError,
	versioned::game::{
		HostCancelNextGameError, HostCancelNextGameRequest, HostCancelNextGameResponse,
		HostRemindNextGameError, HostRemindNextGameRequest, HostRemindNextGameResponse,
	},
	wire, wire_trait,
};

/// Reminders for a product's next game.
#[wire_trait(id = 21)]
#[async_trait::async_trait]
pub trait Game: Send + Sync {
	/// Remind the user when this product's next game starts.
	///
	/// Replaces the reminder this product already holds. Served only to the
	/// game product: any other product, or a host that cannot hold reminders,
	/// gets `Unsupported`. A `startsAt` that is not in the future fails with
	/// `StartsInPast`.
	///
	/// The host asks the OS for what delivers the reminder on that device and
	/// for the calendar, and adds the game to the calendar whatever the lead
	/// time. A refusal of either, or any other reminder the host cannot hold,
	/// fails as a host failure carrying its reason, and the host drops the
	/// reminder the product held. The answer lists what the OS said about each
	/// permission.
	///
	/// ```ts
	/// const result = await truapi.game.remindNextGame({
	///   startsAt: BigInt(Date.now() + 60_000),
	/// });
	/// assert(result.isOk(), "remindNextGame failed:", result);
	/// console.log("calendar:", result.value.calendar);
	/// ```
	#[wire(id = 0)]
	async fn remind_next_game(
		&self,
		cx: &CallContext,
		request: HostRemindNextGameRequest,
	) -> Result<HostRemindNextGameResponse, CallError<HostRemindNextGameError>>;

	/// Drop the reminder. Safe to call whether one is held or not.
	///
	/// ```ts
	/// const result = await truapi.game.cancelNextGame({});
	/// assert(result.isOk(), "cancelNextGame failed:", result);
	/// ```
	#[wire(id = 1)]
	async fn cancel_next_game(
		&self,
		cx: &CallContext,
		request: HostCancelNextGameRequest,
	) -> Result<HostCancelNextGameResponse, CallError<HostCancelNextGameError>>;
}
