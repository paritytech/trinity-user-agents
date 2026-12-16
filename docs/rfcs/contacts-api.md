---
title: "Contacts API"
owner: "@filippovecchiato"
status: draft
---

# RFC — Contacts API

## Summary

_How the implemented pieces fit together is in
[Contacts Pick, End to End](../design/contacts-pick-end-to-end.md)._

A product asks the Host to let the user pick one or more contacts. The Host renders the
picker from its contact directory and returns opaque handles, never the list, names or
accounts. The handle is not an address and cannot be used as one.
Host-owned name labels let users recognize selected handles without sharing the names
or requiring a Profile photo. The game product, Jollity, may also read the usernames of the
contacts of the user, never their accounts.

## Motivation

Each user has a different alias and account per context, so no handle identifies a person across
products, and a contact list is how a user keeps that private notebook. Products cannot use any of it
today, so users paste raw keys. But "send this NFT to a friend" needs one recipient the user chose,
not the address book — so this exposes the interaction rather than the list.

## Approach

Contacts come from the chat lists the Host's chat extensions hold; Hosts keep their own schema
and no new address book is imposed. A Host **renders the picker itself**, so names cross only to the game product. That matters because the only name a Host has for a
contact is often a globally correlatable dotNS username.

```rust
enum ContactPickOutcome {
  Picked { handle: [u8; 32] },
  Dismissed,
  NoContacts,
}

fn host_contacts_pick() -> Result<ContactPickOutcome, HostContactsPickError>;
```

Three outcomes because the retry decision differs: `Dismissed` is worth offering again, `NoContacts`
is not, and a Host with no picker answers `Unsupported`. No permission is requested — the user
selecting a contact is the consent.

The game product, Jollity (`dim2` on every network), may also read the dotNS usernames of the
unblocked contacts of the user, without a prompt:

```rust
fn host_contacts_usernames() -> Result<Vec<String>, HostContactsUsernamesError>;
```

Each username is the bare dotNS label without a top-level domain, and a contact without one is left
out. The list carries no account and no handle. Every other product, and a Host that lists no
usernames, gets `Unsupported`, and the Host is never asked on their behalf. While nobody is signed in,
Jollity gets a domain error with the reason `No active session`.

The handle is one value per contact and product: the same on every Host of this user, different in
every other product, so two products cannot join contacts on it. It is keyed on the user's entropy and
the full product id, network suffix or localhost port included, so no product can turn it back into an account. It is not an address and cannot be turned into one.

### Multi-select audiences

Trait 20 method 0 remains `pick`. Method 1, `pickMany({ selected })`, edits a complete
selection of at most 256 handles. The core deduplicates and resolves the initial
selection before opening the picker; any unresolved handle rejects the whole request.
The host callback `pickContacts(product, ContactSelection { selected })` receives
accounts only inside the trusted host boundary. Confirming an empty selection returns
`Picked { handles: [] }`; closing the picker returns `Dismissed`. Session or directory
invalidation during resolution or confirmation cancels the change.

### Host-owned contact labels

Method 2, `placeLabels({ surfaceWidth, surfaceHeight, slots })`, replaces at most 256
name rectangles. Each slot supplies `{ slot, handle, rect, clip }`, reusing `AvatarRect`.
The host resolves handles and draws directory usernames, or account fallbacks, on its
own layer. Names do not depend on Profile disclosure. Missing contacts leave no label
and produce the same success response; products never receive names or availability.
Surfaces and rectangle sides are bounded to 16384 units, clip sides may be zero, and
slot ids must be unique. Empty slots, connection teardown and session changes clear
the layer. On same-wallet directory invalidation, the host clears stale names and
refreshes the latest live placement without another product request.


## Trade-offs

- A host that serves no picker answers `Unsupported`, which a product cannot retry its way out of.
- `NoContacts` reveals whether the user has any contacts — zero-or-not, never a count.
- No product-rendered contact directory: every selection is a host-owned user interaction.
- The game product reads the username of every contact, a globally correlatable name, without asking
  the user. The core fixes this to the game product, so no other product can be granted it.
- Dropped: returning the list scoped per product (`display_name` was a correlator no scoping fixed,
  and it needed a permission over the whole social graph); one handle shared by every product (a
  global identifier any two products can join on); returning the chat account (transactable, but a global
  identifier any two products can join on); an unkeyed handle, or one keyed on the root account key
  (recoverable by hashing enumerable accounts).

## Signing

Products cannot substitute contact handles for accounts in transactions. The current transaction format omits contact declarations. Requests using older formats with nonempty declarations are rejected.

## Recognition outside signing

A product holds only handles and reserves rectangles for `placeLabels`. The host
draws names in those rectangles without returning a global correlator. Profile avatar
slots remain separate and photo-only, so users can recognize a contact even when that
contact has never shared a profile.
