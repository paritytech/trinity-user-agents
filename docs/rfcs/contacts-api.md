---
title: "Contacts API"
owner: "@filippovecchiato"
status: draft
---

# RFC — Contacts API

## Summary

_How the implemented pieces fit together is in
[Contacts Pick, End to End](../design/contacts-pick-end-to-end.md)._

A product asks the Host to let the user pick a contact. The Host renders an overlay from its Chat
workers' chat lists, the user selects one person, and the product receives one opaque handle — never
the list, a name, or an account. The handle is not an address: the core resolves it when building a
transaction. The game product, Jollity, may also read the usernames of the contacts of the user, never their
accounts.

## Motivation

Each user has a different alias and account per context, so no handle identifies a person across
products, and a contact list is how a user keeps that private notebook. Products cannot use any of it
today, so users paste raw keys. But "send this NFT to a friend" needs one recipient the user chose,
not the address book — so this exposes the interaction rather than the list.

## Approach

Contacts come from the chat lists the Host's chat extensions hold; Hosts keep their own schema
and no new address book is imposed. A Host **renders the picker itself** and resolves handles on request, so names cross only to the game product. That matters because the only name a Host has for a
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
the full product id, network suffix or localhost port included, so no product can turn it back into an account. It is not an address: a product
names it as the recipient and the core substitutes the account when it builds the transaction. A
product-scoped address is not derivable at all, which is why the handle is resolvable rather than
directly usable.

## Trade-offs

- A host that serves no picker answers `Unsupported`, which a product cannot retry its way out of.
- `NoContacts` reveals whether the user has any contacts — zero-or-not, never a count.
- No product-rendered contact UI, every selection is a user interaction, one contact per call,
  read-only.
- The game product reads the username of every contact, a globally correlatable name, without asking
  the user. The core fixes this to the game product, so no other product can be granted it.
- Dropped: returning the list scoped per product (`display_name` was a correlator no scoping fixed,
  and it needed a permission over the whole social graph); one handle shared by every product (a
  global identifier any two products can join on); returning the chat account (transactable, but a global
  identifier any two products can join on); an unkeyed handle, or one keyed on the root account key
  (recoverable by hashing enumerable accounts).

## Substitution at signing (removed)

v0.1 and v0.2 of `create_transaction` let a product declare the handles its call named, and the Host replaced exactly those 32-byte runs with the accounts they resolved to. It declared them rather than passing an offset because an offset is a number the product computes about its own encoding and gets wrong silently, while a declared handle is either in the call or it is not. A Host that could not find one refused, and a handle no contact matched refused the same way.

v0.3 removed this. The signed call returned to the product with the real account in it, so the product learned the account of every contact it paid, and two products paying one contact could link it. The privacy the handle was meant to keep did not hold through `create_transaction`. The request no longer carries `contacts`, the Host no longer substitutes, and the core no longer keeps a handle cache or a signal to clear it. A call that still carries a handle is signed as the bytes it is, so it pays nobody.

Paying a contact needs a call where the Host resolves the handle and submits the transaction itself, returning only its outcome; that call is not specified here.

## Open questions

How a product shows the user which contact they picked outside a signature. A product holds 32 bytes and no name, so it
renders a neutral chip. Two parts close that, and neither is specified here: the Host redraws the name
in its own signing confirmation, which knows the account and is where consent is given, so a product
never needs the name for the flow to be safe; and a product labels the handle itself, letting the user
name those 32 bytes once. A user-supplied label keeps the Host from handing back the correlator that
ruled out `display_name`.
