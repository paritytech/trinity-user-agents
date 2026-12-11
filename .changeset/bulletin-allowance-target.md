---
"@parity/truapi": major
"@parity/truapi-host": major
---

`resourceAllocation.request` version 2 takes a Bulletin allowance target: `BulletinAllowance` carries `undefined` for one
allocation, or the bytes and transactions the product needs in each People period. The wallet asks the person once for
a target and claims until the product's Bulletin authorization covers it, at most the target in one People period; a
request for the active target claims only what is missing, without a prompt. `Allocated` now carries the allocated
resource, and a Bulletin allowance the authorization read from Bulletin. A version 1 caller still requests one
allocation and reads `Allocated` without data. `resourceAllocation.state` reads the authorization of the product's
allowance account without allocating.

Products update two things. A decoded outcome is a tagged value, so a product compares `outcome.tag === "Allocated"`
in place of `outcome === "Allocated"`. A `BulletinAllowance` resource takes a `value`: `undefined`, or the target.

`preimage.setAutoRenew` adds data the product stored on Bulletin to its renewal list, or removes it. One request names
up to 256 keys and applies to all of them or to none, and a renewal list has at most 256 items. It fails with
`NoTarget`, `TargetExceeded`, `NotFound` with the keys Bulletin stores no data under, `TooManyKeys` or `ListFull`. The
wallet submits one prepaid `DataRenewal.renew` per listed item in each retention period while a wallet session runs.
`preimage.status` returns the size of the data, the Bulletin block until which Bulletin stores it, and whether it has
a prepaid renewal. `preimage.list` returns the renewal list. A host paired with a wallet on another device answers it
from its copy of the list and requests the list from the wallet again on every call.

`UserConfirmationReview` and `AllocatableResource` follow the version 2 resource: `BulletinAllowance` carries an
optional target. `CoreStorageKey` has a `BulletinRenewals` slot per wallet, and a `RenewalListCopies` slot per wallet
for a pairing host's copies. A pairing host sends a target, a renewal list change and a renewal list read to the
Account Holder. An Account Holder without them acknowledges each with `DecodingFailed`, and the call fails with the
`Unknown` error.
