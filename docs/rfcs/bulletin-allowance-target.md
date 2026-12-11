---
title: "Bulletin allowance target and auto-renew"
owner: "Karol Kokoszka"
status: draft
---

# RFC — Bulletin allowance target and auto-renew

## Summary

A product requests an allowance target from the [Host][terms]. The target is the amount of Bulletin bytes and
transactions that the product requires per People period to store its data persistently with auto-renew. A product that
doesn't store data persistently requests a target as well. For that product, the target determines only whether the
product can submit data and the priority of its transactions. A product can also request one allocation without a
target, as in RFC-0010.

The Host passes the request to the [Account Holder][terms], which stores the amount of bytes and transactions that
the person approved for the product, as the product's active target. The Account Holder claims for the product's
[allowance account][terms] without a prompt, up to the active target in each People period.

A product turns auto-renew on for data that it stored on Bulletin, and the Account Holder stores the keys and sizes of
that data as the product's renewal list. In each retention period of an item, the Account Holder submits one prepaid
renewal for it. Bulletin takes the bytes of a prepaid renewal from the allowance account's authorization when the
Account Holder submits it, and renews the data at the end of its retention period. The authorization has to exist only
when the Account Holder submits the renewal, so the design doesn't require a runtime change on Bulletin or the People
chain.

The Host doesn't store the target. `request` goes to the Account Holder, which prompts only for a target that differs
from the active one and claims only what is missing, so a repeated request for the active target doesn't prompt the
person or claim again. The claims exist on Bulletin as the allowance account's authorization. The Host returns it with
`Allocated`, and a product reads it with `state`.

New `Preimage` methods turn auto-renew on or off for data on Bulletin, read how long Bulletin stores it, and list the
data for which the product turned auto-renew on. One request turns auto-renew on or off for up to 256 keys, and a
renewal list contains at most 256 items. A Host that is paired with an Account Holder on another device stores a copy
of the renewal list and answers `list` from it.

## Motivation

Bulletin stores data for a retention period. A renewal extends it by another retention period, and takes the size of
the data from the bytes of an authorization of the account that submits the renewal. TrUAPI doesn't have calls to:

- turn auto-renew on or off for a product's data,
- request the Bulletin bytes and transactions that long-term storage claims have to provide for the renewals,
- read the authorization of the product's allowance account.

The product's allowance account receives authorizations from long-term storage claims on the People chain. A person has
a limited number of claims in each People period, and the claims not yet made in a People period are the person's
unused claims. An authorization also has an expiration time. The Account Holder claims only when a product submits
data or allocates a resource, and doesn't renew the product's data, so the data expires at the end of its retention
period.

Requirements:

- **Offline.** The Account Holder can be offline, so the Host answers `state` and `status` from Bulletin, `state` once
  it knows the product's allowance account, and `list` from its copy of the renewal list once it has one.
- **Consent.** The person approves every change in the claims for a product.
- **Idempotence.** A repeated request for the active target doesn't cause a prompt or an extra claim.
- **Separation.** Each product has a separate allowance account, and a call doesn't reveal what another product
  requested.
- **Compatibility.** A product on a Host without the new request version, and a Host paired with an Account Holder
  without target support, each receive a defined result.

## Approach

The design doesn't require a runtime change. It depends on this behavior of Bulletin and the People chain:

- A long-term storage claim on the People chain authorizes the allowance account on Bulletin over XCM. The
  authorization has caps in bytes and transactions, and expires one authorization period after the claim that created
  it.
- A claim for an account whose authorization hasn't expired adds to the caps and doesn't change the expiration. A
  claim after the expiration creates a new authorization.
- Bulletin accepts a prepaid renewal for data that it stores, from an account whose authorization hasn't expired, and
  takes the size of the data from the authorization's bytes at that moment. It rejects a prepaid renewal when the
  bytes left are less than the size.
- Bulletin runs a prepaid renewal at the end of the retention period of the data, and doesn't read the authorization
  again. The next retention period of the data starts at that block.
- Data has one prepaid renewal at most, so Bulletin accepts the next one only after the previous one ran.

The design has five parts:

- A target in the `BulletinAllowance` resource and a `state` method in `ResourceAllocation`.
- Auto-renew methods in `Preimage`.
- The [Host][terms] doesn't store the target. It sends target and auto-renew requests to the Account Holder, stores a
  copy of the renewal list that the Account Holder sends, and reads the allowance account's authorization and the
  product's data from Bulletin.
- The Account Holder stores each product's active target and renewal list, claims within the target, and submits one
  prepaid renewal per item in each retention period.
- Changes to [RFC-0010][rfc-0010].

### ResourceAllocation

Changes to the `ResourceAllocation` trait and its types. `request` has `V2` variants with the changed
`AllocatableResource` and `AllocationOutcome`:

```diff
 pub trait ResourceAllocation: Send + Sync {
     #[wire(id = 0)]
     async fn request(&self, cx: &CallContext, request: HostRequestResourceAllocationRequest) -> …;
+
+    /// Returns the state of each requested resource, read from the chain, and requires no permission. Contacts the
+    /// Account Holder only for what a read needs, such as the account of a product that didn't allocate on this
+    /// Host.
+    #[wire(id = 1)]
+    async fn state(&self, cx: &CallContext, request: HostResourceAllocationStateRequest)
+        -> Result<HostResourceAllocationStateResponse, CallError<…>>;
 }
+
+pub struct HostResourceAllocationStateRequest {
+    pub resources: Vec<ResourceKind>,
+}
+
+pub struct HostResourceAllocationStateResponse {
+    /// One state per requested resource, in the same order.
+    pub states: Vec<ResourceState>,
+}
+
+pub enum ResourceKind {
+    BulletinAllowance,
+}
+
+pub enum ResourceState {
+    BulletinAllowance(BulletinState),
+}

 pub enum AllocatableResource {
     StatementStoreAllowance,
-    BulletinAllowance,
+    /// `None` requests one allocation, as in RFC-0010. `Some` requests a target: bytes and transactions per
+    /// People period, where zero stops automatic claims.
+    BulletinAllowance(Option<BulletinAmount>),
     SmartContractAllowance(DerivationIndex),
     AutoSigning,
 }

 pub enum AllocationOutcome {
-    Allocated,
+    Allocated(AllocatedResource),
     Rejected,
     NotAvailable,
 }
+
+/// The data of an allocated resource, with one variant per `AllocatableResource` variant.
+pub enum AllocatedResource {
+    StatementStoreAllowance,
+    BulletinAllowance(BulletinState),
+    SmartContractAllowance,
+    AutoSigning,
+}
+
+pub struct BulletinAmount {
+    pub bytes: u64,
+    pub transactions: u32,
+}
+
+pub struct BulletinState {
+    /// The allowance account's authorization on Bulletin. `None` when the account doesn't have an authorization
+    /// that hasn't expired.
+    pub authorization: Option<BulletinAuthorization>,
+}
+
+pub struct BulletinAuthorization {
+    /// Bulletin block at which the authorization expires.
+    pub expires_at: u32,
+    pub caps: BulletinAmount,
+    /// Bytes that submissions used.
+    pub stored_bytes: u64,
+    /// Bytes that prepaid renewals used. Bulletin rejects a prepaid renewal when `renewed_bytes` plus the size of
+    /// the data exceeds `caps.bytes`.
+    pub renewed_bytes: u64,
+    /// Transactions that submissions and prepaid renewals used.
+    pub transactions: u32,
+}
```

Versions:

- Each method has its own version. `request` gets `V2` request and response types with the changed
  `AllocatableResource` and `AllocationOutcome`, and `state` is a new method whose types start at `V1`. The Host runs
  each method on the latest types and converts at its edges.
- A `V1` `BulletinAllowance` upgrades to `BulletinAllowance(None)`, so a product with a `V1` client requests one
  allocation and receives the RFC-0010 outcomes. `Allocated(BulletinAllowance(state))` downgrades to `Allocated`, and a
  `V1` product never sees a target.
- A product's client sends one version per method. A Host without `V2` answers a `V2` request with
  `UnsupportedVersion`, and a Host without `state` answers it with `UnsupportedMessage`. The client reports both as the
  `Unsupported` error, without a second attempt on `V1`.

Targets:

- An authorization covers the target when it hasn't expired and its caps are at least the target's bytes and
  transactions.
- A higher target adds claims to the authorization. A lower target applies from the Account Holder's next claim,
  because claims that it already made remain valid. A target of zero stops the claims.
- When the active target doesn't cover the sizes on the renewal list, the Account Holder doesn't submit the prepaid
  renewals that its claims can't pay, and that data expires.
- `request` sends the target to the Account Holder and returns its answer. The Account Holder answers `Allocated`
  after its claims cover the target, and the Host returns `Allocated` after the authorization on Bulletin covers it,
  so `Allocated` means that the product can submit now. The call ends earlier only when the product's deadline passes,
  or when the product cancels the call.

```mermaid
sequenceDiagram
  participant P as Product
  participant H as Host
  participant A as Account Holder
  participant U as Person
  participant PC as People chain
  participant B as Bulletin

  P->>H: request([BulletinAllowance(Some(amount))])
  H->>A: request_resource_allocation(ProductId, [BulletinAllowanceTarget(amount)])
  opt amount differs from the active target
    A->>PC: read the unused claims of the current People period
    A->>U: prompt for the target
    U-->>A: approve
    A->>A: active target = amount
  end
  A->>B: read the authorization of the allowance account
  opt the authorization doesn't cover amount
    A->>PC: Resources.claim_long_term_storage for the missing claims
    PC->>B: authorize the allowance account over XCM
  end
  A-->>H: [Allocated(BulletinAllowanceTarget { allowance_key })]
  H->>B: read the authorization of the allowance account, until it covers amount
  H-->>P: [Allocated(BulletinAllowance(BulletinState))]

  P->>H: state([BulletinAllowance])
  H->>B: read the authorization of the allowance account
  H-->>P: [BulletinAllowance(BulletinState)]
  Note over P,H: from Bulletin, once the Host knows the allowance account
```

What a target request returns:

| Case | Result |
| --- | --- |
| The target is the active one | `Allocated` with the authorization, without a prompt, after the claims that are missing |
| The person approved the target | `Allocated` with the authorization, after the claims that it needs |
| The person declined the target | `Rejected`, and the active target doesn't change |
| The person doesn't have enough unused claims for the target | `NotAvailable`, without a prompt, and the active target doesn't change |
| A claim failed before the answer | `NotAvailable`. The target is the active one from now on, and a repeated request claims what is missing, without a prompt |
| The product's deadline passes before the answer, or before the authorization on Bulletin covers the target | The call fails with the client's timeout error, and the Host sends a withdrawal for an open request to the Account Holder, with the limits the Host section describes |
| The Host doesn't support the `V2` request | The call fails with the `Unsupported` error |
| The Account Holder doesn't support targets | The call fails with the `Unknown` error, together with its other resources |

Reading the state:

- `caps` are what the claims granted, in whole claims, so they can exceed the target.
- A prepaid renewal needs the size of its data in `caps.bytes` minus `renewed_bytes`. Submissions count against
  `caps.bytes` separately, in `stored_bytes`. Transactions count both, in `transactions`.
- An authorization that expired doesn't affect a prepaid renewal that Bulletin already accepted.
- `expires_at`, and `stored_until` from `status`, are Bulletin blocks.

### Preimage

New `Preimage` methods:

| Method | What it does |
| --- | --- |
| `set_auto_renew` | Adds the data under up to 256 keys to the product's renewal list on the Account Holder, or removes it |
| `status` | Returns the size of the data under a key, the Bulletin block until which Bulletin stores it, and whether it has a prepaid renewal |
| `list` | Returns the product's renewal list: the keys and sizes of the data for which the product turned auto-renew on |

Changes to the `Preimage` trait and its types:

```diff
 pub trait Preimage: Send + Sync {
     #[wire(id = 0)]
     async fn lookup_subscribe(&self, cx: &CallContext, request: RemotePreimageLookupSubscribeRequest) -> …;

     #[wire(id = 1)]
     async fn submit(&self, cx: &CallContext, request: RemotePreimageSubmitRequest) -> …;
+
+    /// Requires the `PreimageSubmit` permission. Contacts the Account Holder.
+    #[wire(id = 2)]
+    async fn set_auto_renew(&self, cx: &CallContext, request: RemotePreimageSetAutoRenewRequest)
+        -> Result<RemotePreimageSetAutoRenewResponse, CallError<RemotePreimageSetAutoRenewError>>;
+
+    /// Reads Bulletin, and requires no permission.
+    #[wire(id = 3)]
+    async fn status(&self, cx: &CallContext, request: RemotePreimageStatusRequest)
+        -> Result<RemotePreimageStatusResponse, CallError<RemotePreimageStatusError>>;
+
+    /// Requires no permission. Contacts the Account Holder. A Host with a copy of the list answers from the copy.
+    #[wire(id = 4)]
+    async fn list(&self, cx: &CallContext, request: RemotePreimageListRequest)
+        -> Result<RemotePreimageListResponse, CallError<RemotePreimageListError>>;
 }
+
+/// The largest number of keys in one `set_auto_renew` request, and of items on a renewal list.
+pub const RENEWAL_LIST_MAX_ITEMS: usize = 256;
+
+pub struct RemotePreimageSetAutoRenewRequest {
+    /// At most `RENEWAL_LIST_MAX_ITEMS` keys.
+    pub keys: Vec<Vec<u8>>,
+    pub enabled: bool,
+}
+
+pub struct RemotePreimageSetAutoRenewResponse {}
+
+pub enum RemotePreimageSetAutoRenewError {
+    /// The product doesn't have an active target.
+    NoTarget,
+    /// The sizes on the renewal list, with this data, exceed the bytes of the active target.
+    TargetExceeded,
+    /// Bulletin doesn't store data under these keys of the request.
+    NotFound { keys: Vec<Vec<u8>> },
+    /// The request contains more than `RENEWAL_LIST_MAX_ITEMS` keys.
+    TooManyKeys,
+    /// The renewal list, with this data, would contain more than `RENEWAL_LIST_MAX_ITEMS` items.
+    ListFull,
+    Unknown { reason: String },
+}
+
+pub struct RemotePreimageStatusRequest {
+    pub key: Vec<u8>,
+}
+
+pub struct RemotePreimageStatusResponse {
+    pub size: u64,
+    /// Bulletin block at which the data expires: the block of its last store or renewal plus the retention period.
+    pub stored_until: u32,
+    /// Whether the data has a prepaid renewal, which runs at `stored_until`.
+    pub prepaid_renewal: bool,
+}
+
+pub enum RemotePreimageStatusError {
+    NotFound,
+    Unknown { reason: String },
+}
+
+pub struct RemotePreimageListRequest {}
+
+pub struct RemotePreimageListResponse {
+    pub items: Vec<AutoRenewItem>,
+}
+
+pub struct AutoRenewItem {
+    pub key: Vec<u8>,
+    /// Size of the data, which each prepaid renewal takes from the authorization.
+    pub size: u64,
+}
+
+pub enum RemotePreimageListError {
+    Unknown { reason: String },
+}
```

- `set_auto_renew` requires the `PreimageSubmit` permission. The Account Holder stores the change in the product's
  renewal list. The call doesn't claim, doesn't submit a transaction, and doesn't prompt the person.
- One request contains at most 256 keys, and a renewal list contains at most 256 items. A request applies to all of
  its keys or to none of them.
- The Account Holder accepts new items while the sizes on the renewal list, with the items, are at most the bytes of
  the active target, so a product sets a target before it turns auto-renew on.
- `status` reads Bulletin and requires no permission. `list` requires no permission and returns the renewal list. On
  the Account Holder's device the Host reads the list from the Account Holder. A Host that is paired with an Account
  Holder on another device answers from its copy of the list, as the [Host](#host) section describes.
- The Account Holder submits one prepaid renewal per item in each retention period of its data. Each takes the size of
  the item from the authorization that exists when the Account Holder submits it, so a target's bytes have to be at
  least the sum of the sizes on the renewal list.
- Turning auto-renew off removes the item from the renewal list. A prepaid renewal that the Account Holder already
  submitted still runs, and the data expires at the end of the retention period that follows.

Turning auto-renew on, the prepaid renewals that follow, and the `status` and `list` calls:

```mermaid
sequenceDiagram
  participant P as Product
  participant H as Host
  participant A as Account Holder
  participant PC as People chain
  participant B as Bulletin

  P->>H: set_auto_renew(keys, true)
  H->>B: read the sizes of the data under keys
  H->>A: turn auto-renew on for keys, with their sizes
  A->>A: add keys and sizes to the renewal list of the product
  A-->>H: done
  H->>H: apply the change to the copy of the list, when the Host has one
  H-->>P: Ok

  loop In each retention period, while the Account Holder's app runs
    A->>B: read the authorization of the allowance account, and which items don't have a prepaid renewal
    opt the authorization expired, or doesn't have enough bytes left for those items
      A->>PC: Resources.claim_long_term_storage for the missing claims, within the active target
      PC->>B: authorize the allowance account over XCM
    end
    A->>B: DataRenewal.renew(key) for each of those items, signed with the allowance key
    B->>B: take the size of each item from the authorization
  end
  Note over B: at the end of an item's retention period, Bulletin renews it and doesn't read the authorization

  P->>H: status(key)
  H->>B: read the data and its prepaid renewal
  H-->>P: size, the block until which Bulletin stores the data, and whether it has a prepaid renewal

  P->>H: list()
  alt the Host has a copy of the list
    H-->>P: keys and sizes from the copy
    H->>A: request the renewal list of the product
    A-->>H: keys and sizes
    H->>H: replace the copy
  else the Host doesn't have a copy
    H->>A: request the renewal list of the product
    A-->>H: keys and sizes
    H->>H: store the copy
    H-->>P: keys and sizes
  end
```

What `set_auto_renew` returns:

| Case | Result |
| --- | --- |
| The renewal list already matches the requested state | `Ok` |
| The Account Holder added the items or removed them | `Ok` |
| The product doesn't have an active target | `NoTarget` |
| The sizes on the renewal list, with the items, exceed the bytes of the active target | `TargetExceeded` |
| The product turns auto-renew on for keys under which Bulletin doesn't store data | `NotFound` with those keys |
| The request contains more than 256 keys | `TooManyKeys` |
| The renewal list, with the items, would contain more than 256 items | `ListFull` |
| The Account Holder doesn't support auto-renew | The call fails with the `Unknown` error |
| The product's deadline passes before the answer | The call fails with the client's timeout error |

A request that returns an error doesn't change the renewal list. After `NoTarget` or `TargetExceeded`, the product
requests a target that covers its renewal list, because `set_auto_renew` doesn't change the target.

The limit of 256:

- A Host on another device sends a `set_auto_renew` request to the Account Holder, and receives a renewal list from
  it, as one statement each. The Accounts Protocol doesn't split a message over several statements.
- One item is 41 bytes in such a statement: a 32-byte key with its length byte, and a size of 8 bytes. 256 items are
  about 10.5 KiB.
- The statement store accepts a statement only within the statement allowance of the account that signs it. On the
  People chain of the preview network, the allowance of an account with a statement-store claim is 51,200 bytes for
  two statements together, and the People chain can change that value. A statement with 256 items is a fifth of it.
- A message between a product and the Host doesn't have such a limit.

Periods:

- In the Polkadot People runtime, a People period is 14 days of chain time. On Bulletin, the authorization period and
  the retention period are 201,600 blocks each, 14 days at one block per 6 seconds. A People period starts at a fixed
  time, an authorization at the claim that creates it, and a retention period at the data's last store or renewal, so
  the three don't start together.
- `stored_until` and `expires_at` are Bulletin blocks. A product that needs a date derives it from the block number
  and the block time. Bulletin targets one block per 6 seconds, and a missed block makes the real time later, so a
  derived time is a lower bound.
- A prepaid renewal runs at the end of the retention period in which the Account Holder submitted it, also when the
  authorization that paid for it has expired by then.
- When a retention period of an item ends without a prepaid renewal, the data expires, and `status` returns
  `NotFound`. The item remains on the renewal list. After the product submits the data again, the Account Holder
  submits prepaid renewals for it again.

### Host

- The Host doesn't store the target. The Account Holder stores the target and the renewal list. The claims exist on
  Bulletin as the allowance account's authorization, which the Host reads from Bulletin.
- The Host knows a product's allowance account and allowance key from an allocation that it made, whose answer
  contains the key. For a product that allocated on another Host, it requests the allowance key from the Account
  Holder when `state` needs the account, and caches it. The request contains no amount, so the active target doesn't
  change. It waits for the Account Holder like any other request, and the call fails with the client's timeout error
  when the product's deadline passes first. The shape of the request and whether it prompts are an open question.
- `request` sends the target to the Account Holder. When the Account Holder answers `Allocated`, the Host reads the
  authorization until it covers the target, because the authorization arrives on Bulletin over XCM after the claims,
  and returns `Allocated` with it. It returns any other outcome as is.
- `request` with `BulletinAllowance(None)` goes to the Account Holder as RFC-0010's `BulletinAllowance`, with the
  `on_existing` policy, and the Host returns `Allocated` with the authorization as for a target.
- `request` returns when the Account Holder's answer arrives and the authorization covers the target. When the
  product's deadline passes first, or the product cancels the call, the client withdraws the request, and the Host
  sends the withdrawal to the Account Holder as [SSO request cancellation][sso-cancellation] describes. The Account
  Holder receives the withdrawal only while the request is the newest one on the channel, a withdrawal after the
  person's approval stops only the claims not yet started, and claims made before it remain valid. The client's
  default deadline is two minutes, and a product that expects slower approvals raises it with `requestTimeoutMs`.
- A product that reloads during a request calls `request` again, and the Account Holder answers without a prompt when
  the target is the active one.
- When the Account Holder acknowledges a request with `DecodingFailed`, the call fails with the `Unknown` error, as
  for any request that the Account Holder doesn't decode.
- `state` returns the authorization when it hasn't expired at the Bulletin block of the read. Storage can still
  contain an expired authorization, because Bulletin doesn't remove it when it expires.
- `set_auto_renew` returns `TooManyKeys` for a request with more than 256 keys, without contacting the Account Holder.
  To turn auto-renew on, it reads the sizes of the data from Bulletin, returns `NotFound` with the keys under which
  Bulletin doesn't store data, and otherwise sends the keys and the sizes to the Account Holder in one request. To turn
  it off, it sends the keys. `status` reads Bulletin.
- A Host that is paired with an Account Holder on another device stores a copy of each renewal list that the Account
  Holder sent, per person and product. The copy remains on the Host across restarts and after the person signs out,
  and a later session of the same person uses it again.
- `list` returns the copy when the Host has one, without waiting for the Account Holder, and requests the renewal list
  from the Account Holder in the same call. The answer replaces the copy, so the next `list` returns it. At most one
  such request per renewal list is open at a time. Without a copy, `list` waits for the Account Holder's answer,
  stores it as the copy and returns it.
- After the Account Holder accepts a `set_auto_renew` request, the Host applies the same change to its copy. The Host
  discards the answer to a list request that it sent before that change, because the answer doesn't contain the
  change.
- `list` doesn't state whether its answer is the copy. The copy can lack a change that another Host made, until the
  answer to a later list request arrives.
- A Host on the Account Holder's device doesn't store a copy. It reads the renewal list from the Account Holder.
- The Host doesn't show its own confirmation for a target, and `on_existing` doesn't apply to a target.

### Account Holder

- The Account Holder stores one target and one renewal list per product on the device. It replaces the active target
  only after the person approves a new target. Without an active target for the product, for example on a new device,
  it prompts for the target as for a new one.
- The Account Holder prompts the person for a target that differs from the active one, including a lower target and a
  target of zero, and doesn't prompt for the active target again. A declined target doesn't change the active one, so a
  request for it prompts again.
- The Account Holder translates a target into a number of claims. Each claim grants a fixed amount of bytes and
  transactions, which the People chain's runtime sets per membership, so the number of claims for a target is the
  larger of two quotients, bytes over the claim's bytes and transactions over the claim's transactions, each rounded
  up. The Host doesn't count claims. It sends and reads bytes and transactions.
- Before it prompts for a new or higher target, the Account Holder counts the claims that all targets, including the
  new one, still need in the current People period. When the person doesn't have enough unused claims for them, the
  Account Holder answers `NotAvailable`, and doesn't prompt or claim.
- The Account Holder claims for a product when a target request arrives, and when a prepaid renewal needs bytes that
  the allowance account's authorization doesn't have. It reads the authorization from Bulletin, claims only what is
  missing, and claims at most the active target for a product in one People period.
- The Account Holder answers `Allocated` after its claims cover the target. When a claim fails before the answer, it
  answers `NotAvailable`, and the claims that it made remain valid, so a repeated request claims only what is missing.
- The Account Holder changes a renewal list only on a request that turns auto-renew on or off, and doesn't prompt the
  person for it.
- The Account Holder applies a request to all of its items or to none of them. It answers `TooManyKeys` to a request
  with more than 256 items, and `ListFull` to a request after which the renewal list would contain more than 256
  items. It doesn't add an item that the renewal list already contains, and it accepts a request that adds nothing
  also when the active target no longer covers the renewal list.
- When a renewal list changes, and at least once in each retention period while its app runs, the Account Holder
  reads from Bulletin which items of each renewal list don't have a prepaid renewal. It claims the bytes that their
  renewals need and the authorization doesn't have, waits until the authorization on Bulletin has them, and submits
  one prepaid renewal per item, signed with the allowance key.
- The Account Holder doesn't submit a prepaid renewal that its claims can't pay, for example when the person doesn't
  have enough unused claims. It submits that renewal later, once its claims can pay for it, if the data's retention
  period hasn't ended.
- The Account Holder claims with the person's `People` (full-person) membership, and with the `LitePeople` membership
  only when the person doesn't have a `People` membership.
- An Account Holder without target support doesn't decode the new variant, so it acknowledges a request that contains a
  target with `DecodingFailed`, and the call fails.

### Changes to RFC-0010

- `ApAllocatableResource` has a new variant next to `BulletinAllowance`, `BulletinAllowanceTarget`, with the amount.
  `ApAllocatedResource` has a new variant, `BulletinAllowanceTarget`, which contains the allowance key.
- The Host sends a target in the same `ResourceAllocationRequest` as the other resources. An Account Holder without
  target support acknowledges that request with `DecodingFailed`, and the call fails together with its other
  resources.
- The Accounts Protocol has two new requests. One turns auto-renew on or off for data of a product, with up to 256
  keys and, to turn it on, the size of the data under each key. The other returns the product's renewal list. Each
  request and each answer is one statement. An Account Holder without them acknowledges each with `DecodingFailed`,
  and the call fails with the `Unknown` error.
- The Account Holder makes automatic claims and submits prepaid renewals only for a product with a target, which
  replaces the rule "Renewal is not a product concern" for Bulletin.
- For a product with an active target, the Account Holder answers a `BulletinAllowance` request as with the `Ignore`
  policy, whatever policy the Host sent: it returns the allowance key and doesn't claim. A product with a target gets
  claims only through the target. RFC-0010's `Increase` for a repeated request applies only to a product without a
  target.
- Long-term storage claims are counters within a People period, and a new claim doesn't evict an older one. The Account
  Holder answers `NotAvailable` when the person doesn't have enough unused claims for a higher target, in place of
  RFC-0010's eviction prompt.

## Trade-offs

- `request` and `set_auto_renew` go to the Account Holder, so the Account Holder has to be online for them, and the
  product's deadline bounds the wait. The same applies to `list` on a paired Host that doesn't have a copy of the
  renewal list yet. `state` and `status` read Bulletin without the Account Holder, `state` once the Host knows the
  allowance account, and `list` returns the Host's copy once the Host has one.
- `list` on a paired Host can return a copy that lacks a change another Host made. The change appears in the `list`
  call after the one whose list request the Account Holder answered.
- Every `list` on a paired Host with a copy sends a list request to the Account Holder. The request channel of a
  session stores one statement, so while the Account Holder is offline a list request can replace an earlier request
  that the Account Holder didn't read, and a later request can replace the list request.
- A renewal list contains at most 256 items, and one request at most 256 keys, because each is one statement between
  a Host and the Account Holder. A product can't turn auto-renew on for more data than that.
- `set_auto_renew` doesn't claim, so a product sets a target that covers its renewal list first.
- On an Account Holder without target support, a request that contains a target fails together with its other
  resources, so a product that uses the other resources on such an Account Holder requests the target in a call of its
  own.
- The Host learns the state of the claims from the chain, so `state` shows a missing authorization without a reason. A
  product learns the reason of a failed claim only from the answer to a target request.
- A failed claim leaves the claims made before it on the chain. Claims outside targets, for example for a
  `BulletinAllowance` request without a target or for a data submission, use the same unused claims, so a claim for a
  prepaid renewal can still fail.
- `request` blocks until the person's decision, the claims and the authorization on Bulletin, so a target request can
  take minutes. The product's deadline bounds it. A withdrawal closes the person's prompt only while the request is
  the newest one on the channel, and the Account Holder can still make claims that the withdrawal arrived too late to
  stop.
- The Account Holder's app has to run at least once in each retention period of every item on a renewal list. When a
  retention period ends without a prepaid renewal, the data expires, so a person who doesn't open the app for a whole
  retention period loses the data.
- The Account Holder submits one transaction per item in each retention period.
- The active target and the renewal list exist only on the Account Holder's device, and a paired Host's copy of the
  list isn't a source for them. On a new device, the product requests the target and turns auto-renew on again.
- Bulletin runs a limited number of renewals in one block, and a prepaid renewal over that limit fails. The Account
  Holder can't prevent that.

## Open questions

- Host confirmation: should the Host confirm a target before it sends it? Without a Host confirmation, the person
  approves a target only on the Account Holder.
- Declined targets: should the Account Holder remember a target that the person declined, and answer `Rejected`
  without a prompt when the product requests it again? Without such a memory, a product that requests a declined
  target on every start prompts the person on every start.
- Reload during a request: when a product reloads while its request is open on the Account Holder, the second
  `request` is a newer request on the channel, after which the Host can't withdraw the first one, and its prompt
  remains open. Should the Host withdraw the first request when the product's client disconnects, before it sends the
  second one, so that the second one prompts again, or should the Account Holder answer both requests with one
  decision?
- Allowance key on another Host: a Host that didn't allocate for a product has neither its allowance account nor its
  allowance key, and `state` needs the account. The Host can't derive the account, because it is hard-derived from the
  root key, so it has to contact the Account Holder anyway, and a request for the key would return the account with
  it. The key is secret material, so the consent-free rule that [RFC-0022][rfc-0022] applies to the product subtree's
  public key doesn't apply to it, and RFC-0010 returns an existing key only through an allocation request with the
  `Ignore` policy. Should the Accounts Protocol get a request for the allowance key, and does it prompt?
- Allowance keys at pairing: should the Host request the allowance keys of the products with a target at pairing, as
  the SSO background availability model that [RFC-0024][rfc-0024] refers to prefetches, so that `state` on a new Host
  doesn't wait for the Account Holder? The Account Holder knows those products from their active targets, and a
  product without a target would still need the request on first use.
- Two renewals in one People period: a People period, an authorization and a retention period don't start together, so
  two prepaid renewals of one item can fall into one People period, and a target of the sum of the sizes on the renewal
  list then doesn't cover the second one. Should the Account Holder submit the second renewal in the next People
  period, or should a product size its target at twice that sum?
- First renewal: should a `set_auto_renew` request that turns auto-renew on return only after the Account Holder
  submitted the first prepaid renewals, so that `Ok` means that Bulletin stores the data for one more retention
  period? The call would then block until the claims and the authorization on Bulletin, as `request` does.
- Larger renewal lists: a renewal list contains at most 256 items because the Account Holder returns it in one
  statement. Should `list` and the Accounts Protocol return the items in pages, so that a renewal list can contain
  more?
- Recovery on a new device: Bulletin stores each prepaid renewal that hasn't run yet under the content hash of its
  data, with the account that submitted it, and the allowance account derives from the person's root key. Should the
  Account Holder on a new device rebuild a renewal list from the prepaid renewals of the product's allowance account?
  Bulletin doesn't index them by account, a prepaid renewal exists only until it runs, and the target isn't on
  Bulletin.
- Transfer between devices: should the active target and the renewal list move from the person's old device to a new
  one, and through which mechanism?
- Unreadable claims: when the Account Holder can't read the person's unused claims, because the People chain isn't
  available or the person doesn't have a membership, should a target request return `NotAvailable` for the target
  and still serve its other resources, as it does after a failed claim, or should the whole call fail?
- Implicit targets from `set_auto_renew`: should turning auto-renew on raise the product's target by the sizes of the
  items per People period, and turning it off lower it, as RFC-0010's implicit allocation does for a submission
  without an allowance, with `request` as the explicit form of the same change? The person approves every change of
  the claims, so each `set_auto_renew` request that needs more claims would prompt on the Account Holder in the middle
  of the Preimage call, and the call would block until the decision, as `request` does. Open with it: whether the
  prompt shows the items or the new target, whether the Host confirms as well, and what `set_auto_renew` returns when
  the person declines.
- Persistent submissions: should `submit` get a `persistent` flag that stores the data and turns auto-renew on in one
  call, and raises the target implicitly as above? The same prompt questions apply. A submission without an allowance
  already claims implicitly under RFC-0010, with a prompt, so one call could prompt twice: once for the allowance and
  once for the target.
- Claims per People period: should the People chain provide a batch claim, or should the Account Holder submit single
  claims in parallel? A target needs several claims in each People period, and each claim is one unsigned transaction
  with one ring-VRF proof for the context of its People period and counter.

[rfc-0010]: 0010-allowance.md
[rfc-0022]: 0022-account-derivations.md
[rfc-0024]: 0024-personhood-as-product.md
[sso-cancellation]: sso-request-cancellation.md
[terms]: 0010-allowance.md#terminology
