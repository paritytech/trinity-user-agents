//! Unified [`Contacts`] trait.

use crate::{
	CallContext, CallError,
	versioned::contacts::{
		HostContactsPickError, HostContactsPickRequest, HostContactsPickResponse,
		HostContactsPickManyError, HostContactsPickManyRequest, HostContactsPickManyResponse,
		HostContactsPlaceLabelsError, HostContactsPlaceLabelsRequest, HostContactsPlaceLabelsResponse,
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
	/// The handle is not an address and cannot be turned into one. To pay the
	/// person it names, put the handle where the recipient goes in the call and
	/// list it in `contacts` on the transaction payload: the host replaces it
	/// with their account before anything is signed or shown. A handle sent
	/// anywhere else is 32 bytes that resolve to nobody.
	///
	/// Profile also accepts handles as recipients and selectors without
	/// returning accounts or profile data.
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

	/// Edit a complete selection in the host's multi-select contact picker.
	///
	/// `selected` preselects existing handles. Confirming none returns `Picked`
	/// with an empty list; closing without confirming returns `Dismissed`.
	/// An unresolved handle rejects the whole request.
	///
	/// ```ts
	/// const result = await truapi.contacts.pickMany({ selected: [] });
	/// assert(result.isOk(), "contacts.pickMany failed:", result);
	/// console.log("selection outcome:", result.value.outcome.tag);
	/// ```
	#[wire(id = 2)]
	async fn pick_many(
		&self,
		_cx: &CallContext,
		_request: HostContactsPickManyRequest,
	) -> Result<HostContactsPickManyResponse, CallError<HostContactsPickManyError>> {
		Err(CallError::unavailable())
	}

	/// Draw contact names in host-owned rectangles over the product surface.
	///
	/// Labels do not require a shared Profile photo or disclosure. The response
	/// reveals no name, identity or per-slot availability. Each call replaces
	/// the previous placement; empty `slots` clears it.
	///
	/// ```ts
	/// const result = await truapi.contacts.placeLabels({
	///   surfaceWidth: 640,
	///   surfaceHeight: 480,
	///   slots: [],
	/// });
	/// assert(result.isOk(), "contacts.placeLabels failed:", result);
	/// ```
	#[wire(id = 3)]
	async fn place_labels(
		&self,
		_cx: &CallContext,
		_request: HostContactsPlaceLabelsRequest,
	) -> Result<HostContactsPlaceLabelsResponse, CallError<HostContactsPlaceLabelsError>> {
		Err(CallError::unavailable())
	}
}
