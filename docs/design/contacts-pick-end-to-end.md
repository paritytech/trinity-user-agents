---
title: "Contacts Pick, End to End"
type: design
status: draft
---

# Contacts Pick, End to End

_Traces one contact selection through every layer. The design rationale is in
[RFC — Contacts API](../rfcs/contacts-api.md); this is how the pieces fit._

## Summary

A product asks for a contact and gets back 32 bytes. The host draws the picker, so the names stay
host-side; the core turns the chosen account into a **handle**, a keyed hash of that account under
the user's own entropy. The handle is not an address and cannot be turned into one.

## Who holds what

```
product         handle (32 bytes)                          never an account or the list
  │
  │ contacts.pick
  ▼
core            handle_key = f(root entropy source)      — mints handles
  │ ContactsPlatform::pick_contact
  ▼
host            the contact list, the names, the picker UI
```

The `handle_key` is derived from the user's root entropy source, not from an account key, so a
handle cannot be recovered by hashing enumerable accounts. One contact has one handle across every
product and every host of this user, and two users have different handles for the same contact.

## Pick

1. Product calls `contacts.pick`.
2. Core checks a session exists and a contacts platform is installed. Neither means `Unsupported`
   or `NotConnected`, answered without an overlay ever being raised. There is no permission step:
   the user selecting a contact **is** the consent.
3. Core calls `ContactsPlatform::pick_contact(product_id)`.
4. Host draws its own picker over whatever is on screen, naming the requesting product.
5. User taps someone. The host answers `Picked { account }`, `Dismissed`, or `Unsupported`.
6. Core hashes the account under `handle_key` and returns `Picked { handle }`.

The product-facing outcome is `Picked / Dismissed / NoContacts`; `Unsupported` is a call error, not
an outcome. The three are distinct because the retry decision differs — `Dismissed` is worth
offering again, `NoContacts` is not, and a host with no picker will never have one.

## Where it lives

| Layer | Path |
| --- | --- |
| Wire trait | `rust/crates/truapi/src/api/contacts.rs` |
| `ContactHandle`, `ContactPickOutcome` | `rust/crates/truapi/src/v01/contacts.rs` |
| Host syscall trait | `rust/crates/truapi/src/platform.rs` (`ContactsPlatform`) |
| `pick` handler | `rust/crates/truapi/src/runtime.rs` |
| Minting | `rust/crates/truapi/src/runtime/contacts.rs` |
| Native callback boundary | `rust/crates/truapi/src/native/callbacks.rs` (`NativeContactsCallbacks`) |
| iOS bridge + picker | `hosts/ios/polkadot-app/Modules/Products/TrUAPI/AppContactsHostBridge.swift`, `Modules/Products/APContactPick/` |
| Android bridge + picker | `hosts/android/feature/products/impl/.../truapi/AppContactsHostBridge.kt`, `presentation/truapiContactPick/` |
| Headless host | `rust/crates/truapi-host-cli/src/contacts.rs` |

## Implementing it on a host

Serve `pick_contact(product_id)`. A JS host also serves `contactUsernames`, and native hosts get a
default for it. Beyond that:

- **Answer `NoContacts` rather than draw an empty sheet.**
- **Drop blocked contacts.** Offering someone the user refused is worse than offering nobody.
- **Answer a dismissal.** The core blocks on the reply, so a picker the user swipes away must
  resolve as naming nobody rather than leaving the call outstanding.
- **Name the product.** The user is deciding who to tell, so the sheet says who is asking.
- **Never send the accounts of the list.** `contact_usernames` hands the core usernames only, which
  it serves to Jollity alone.
- **Name handles from the core.** To draw a handle a product holds, mint the handles of the people
  the host knows for that product with `contact_handles(product_id, accounts)` and keep the index per
  session and product. The core caches none of them. Web hosts reach it through `contactHandles`;
  the iOS and Android host runtimes do not expose it yet.
