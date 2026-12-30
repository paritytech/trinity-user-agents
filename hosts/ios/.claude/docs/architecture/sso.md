# SSO / Paired Hosts

## Overview

The core pairs, serves, stores and unpairs the hosts paired with the wallet. The app shows the
screens and keeps what the core cannot do yet: the statement slot of each paired host, the chat
broadcast that tells contacts of a device, and device sync. App code names a paired host by the
generated `PairedHost`, `PairedSsoPeer` and `PairedHostChange`.

## Key Components

All under `Modules/PolkadotSignIn/Services/` unless a path is given.

- `PairedHostsProviding` (`CorePairedHosts`): the only way in, `pair`, `unpair`, `hosts`, `observeHosts`
- `PendingHostPairing`: gives the core's `PairHost` question to the sheet that started the pairing
- `PairedHostSlots`: answers the core's `allocatePairedHostSlot` and `releasePairedHostSlot` over the
  statement store allowance manager
- `PairedHostsCoordinator` (in `ServiceCoordinator`): holds the core's `servePairedHosts()` stream while
  the app is interactive and tells contacts of each host added or removed
- `PolkadotSignInService` (`Modules/URLHandling/`): hands a `pair` link to the sign-in sheet
- `RustHostRuntimeBridge` (`Modules/Products/TrUAPI/`): carries the core's callbacks to the three above

## Architecture

```
pair link (scan, deeplink)
        ↓
PolkadotSignIn sheet ── pair(deeplink:confirmer:) ──→ core
        ↑                                              │ reads the code
        └── PendingHostPairing ←── confirmUserAction(.pairHost)
                                                       │ user approves (device authentication)
PairedHostSlots ←── allocatePairedHostSlot ────────────┤
                                                       ↓ stores the host, answers the pairing host
PairedHostsCoordinator ←── servePairedHosts() ── .added / .removed
        ↓
DeviceMessageBroadcaster (contacts)
```

Requests from a paired host are served by the core. The confirmations they raise arrive at the
runtime-level bridge like any other and are shown by its prompt routers.

## Wire Coding

When adding `Data` fields to SCALE messages, check the counterpart codec first: SDK `Bytes()`
is compact-length-prefixed (Swift `Data`'s default ScaleCodable), while `Bytes(n)` / `[u8; N]` is
fixed-size raw bytes with no prefix — decode those with `readAndConfirm(count:)` and encode with
`appendRaw(data:)`. Mixing the two decodes without error on some inputs and corrupts every field
after; pin the byte-level layout with a test.

### Account derivation selector

Every wire field that picks an account inside a product subtree carries one selector type,
`Either<u32, [u8;32]>` (`ProductAccountSelector` in `Products`): `ProductAccountId.derivationIndex`,
the proof-context suffix, `PaymentTopUpSource.productAccount`, and
`AllocatableResource.smartContractAllowance`. SCALE is `0x00 ++ u32-LE` | `0x01 ++ 32 raw bytes`;
JSON is a number | `0x`-prefixed 32-byte hex string. Don't invent per-field index encodings —
reuse the selector.

### Wire contracts require pinned vectors

Cross-platform wire layouts (message enum indices, fixed-size fields, selector encodings,
derivation outputs) must be pinned with exact-byte vector tests shared with other platforms — round-trip
tests pass even when both directions are consistently wrong. Current pins live in
`ProductAccountSelectorCodingTests`, `ProductSubtreeMessageTests`, and the `KeyDerivation`
package tests.

## Hard Rules

1. **The core owns pairing.** Do not decode pairing codes or SSO requests in Swift, and keep no store of
   paired hosts. Read them through `PairedHostsProviding`.
2. **Explicit user consent.** A host pairs only after the user approves the sheet, behind device
   authentication. A `PairHost` question no sheet waits for is declined.
3. **One pairing at a time.** `PendingHostPairing` refuses a second pairing while one runs.
4. **One serving stream.** The core serves once and stops when a `servePairedHosts()` stream ends, so only
   `PairedHostsCoordinator` holds one.
5. **Slots follow the core.** Allocate and release a paired host's statement slot only from the two bridge
   callbacks. At startup the coordinator releases unused device slots when no pairing is in progress.
   A pairing waits for any cleanup already running so it keeps its slot until the core saves the host.

## Seams

| Seam                 | Where                                            | When to touch                          |
|----------------------|--------------------------------------------------|----------------------------------------|
| Paired hosts         | `Modules/PolkadotSignIn/Services/PairedHosts.swift` | Pairing, unpairing, reading the hosts |
| Pairing sheet        | `Modules/PolkadotSignIn/SignIn/`                 | Consent screen, device limit screen    |
| Linked devices       | `Modules/PolkadotSignIn/LinkedDevices/`, `DeviceDetails/` | List, details, removal        |
| Statement slots      | `Modules/PolkadotSignIn/Services/PairedHostSlots.swift` | Slot allocation for a paired host |
| Serving and contacts | `Modules/PolkadotSignIn/Services/PairedHostsCoordinator.swift` | Lifecycle, device broadcasts |
