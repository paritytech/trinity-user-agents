//! Unified [`Contacts`] trait.

use crate::{
	CallContext, CallError,
	versioned::contacts::{
		HostContactsPickError, HostContactsPickRequest, HostContactsPickResponse,
		HostContactsUsernamesError, HostContactsUsernamesRequest, HostContactsUsernamesResponse,
	},
	wire, wire_trait,
};

/// User-mediated access to the user's contacts.
///
/// The picker is how every product reaches a contact. It opens an overlay the
/// host draws from the chat lists its chat extensions hold, and returns only
/// the person the user selected. Accounts, and every contact the user did not
/// pick, stay host-side.
///
/// That is also why there is no permission to request: the user choosing a
/// contact in host UI is the consent. The one exception is the game product,
/// Jollity, which may also read the dotNS usernames of the contacts of the
/// user, never their accounts.
#[wire_trait(id = 20)]
#[async_trait::async_trait]
pub trait Contacts: Send + Sync {
	/// Ask the host to let the user pick one contact.
	///
	/// Resolves with the chosen contact's handle, or with why nothing was
	/// chosen. A host that serves no picker answers `Unsupported`.
	///
	/// The handle is not an address and cannot be turned into one. A call that
	/// carries a handle is signed as given, so a product cannot pay the person
	/// it names through `create_transaction`. Paying a contact needs a call
	/// where the host resolves the handle and submits the transaction itself,
	/// returning only its outcome; until that exists, a product pays an
	/// account it already holds.
	///
	/// ```ts
	/// const result = await truapi.contacts.pick({});
	/// assert(result.isOk(), "contacts.pick failed:", result);
	/// const outcome = result.value.outcome;
	/// switch (outcome.tag) {
	///   case "Picked":
	///     console.log("picked:", outcome.value.handle);
	///     break;
	///   case "Dismissed":
	///     console.log("the user closed the picker; worth offering again");
	///     break;
	///   case "NoContacts":
	///     console.log("nothing to pick from");
	///     break;
	/// }
	/// ```
	#[wire(id = 0)]
	async fn pick(
		&self,
		_cx: &CallContext,
		_request: HostContactsPickRequest,
	) -> Result<HostContactsPickResponse, CallError<HostContactsPickError>> {
		Err(CallError::unavailable())
	}

	/// Return the dotNS usernames of the chat contacts of the user.
	///
	/// Served only to the game product, `dim2` on every network, with no prompt.
	/// Any other product, and a host that lists no usernames, gets `Unsupported`.
	/// While nobody is signed in, the game product gets a `Domain` error whose
	/// reason is `No active session`.
	///
	/// ```ts
	/// const result = await truapi.contacts.usernames({});
	/// if (result.isErr()) {
	///   const refusal =
	///     result.error.tag === "Domain" && result.error.value.tag === "V1"
	///       ? result.error.value.value.reason
	///       : result.error.tag;
	///   assert(
	///     refusal === "Unsupported" || refusal === "No active session",
	///     "contacts.usernames failed:",
	///     result,
	///   );
	///   console.log("contact usernames are not served here:", refusal);
	/// } else {
	///   console.log("contact usernames:", result.value.usernames);
	/// }
	/// ```
	#[wire(id = 1)]
	async fn usernames(
		&self,
		_cx: &CallContext,
		_request: HostContactsUsernamesRequest,
	) -> Result<HostContactsUsernamesResponse, CallError<HostContactsUsernamesError>> {
		Err(CallError::unavailable())
	}
}
