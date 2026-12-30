---
title: "Coinage Layer — component model"
status: "Proposal"
---

# Coinage Layer — component model

This document specifies the coinage layer as 22 components. For each component it states what the component owns, the interface it presents and the rules it must keep. Each component can be reviewed on its own.

§7 argues that the components together give the system the properties it needs. This does not follow from each component being correct on its own, so §7 makes the argument separately, and it can be checked separately.

Throughout, **the layer** means the coinage layer. The durability layer, which submits the coinage layer's transactions and judges their outcome, is always named in full.

## 1. What the layer does not own

The layer uses seven things that it does not hold itself. Each is supplied from outside:

| Interface | What it supplies |
|---|---|
| **Chain** | State reads at a named block |
| **Durability layer** | A record per transaction, its submission and its status, and background execution while any record is open (below) |
| **Store** | The [shared store](store-contract.md): transactions that span the layer, the durability layer and the layers above, on a store that is never restored |
| **Clock** | The current time, as an argument wherever time matters |
| **Root entropy** | The seed every key derives from |
| **Installation** | The identifier of the current installation and the state of its registration, from the core's `installation` module (below) |
| **Privacy policy** | The thresholds that set how much availability is given up for privacy (A4) |

Given the same seven inputs, the layer is deterministic: two implementations with the same seed, against the same chain, produce the same on-chain effects and the same records. This is what makes conformance between implementations testable.

An installation identifier must be unique across every reinstallation on the same seed. If one repeated, the new installation would derive the same keys as an earlier one, which is exactly what installation identifiers exist to prevent.

**The store carries one obligation beyond atomicity: it is never restored.** A host must exclude the store from every backup and device-transfer mechanism it offers, so that the seed is the only thing that survives a wipe. The layer cannot enforce this. It cannot detect a violation either: a restored store is byte-identical to one the layer wrote itself, so no marker inside the store can tell the two apart. Instead, the layer is designed to work correctly when the store is missing: a fresh store means a fresh derivation namespace (G3), and everything the layer needs to find what other installations hold is published on chain rather than kept locally (F4). A host that restores the store anyway makes the layer re-derive identifiers it already handed to payees.

**The purse metadata could be the one exception.** Each purse's name, creation time and tag record no used key, so restoring them would make the layer re-derive nothing. The layer has no such restore yet. The coins come from the chain: a reconstruction puts what it finds back into the purse it was found under (B2 invariant 5). What a reinstall loses is which caller owned a purse.

### The chain

The chain is the coinage pallet [coinage pallet] on the People chain and, for the installation registry, the AccountDataStore contract on Asset Hub (F4 invariant 4). The layer reads chain state at a named block (F1) and submits transactions only through the durability layer. It relies on the following facts about the chain. A3 checks the values these facts depend on.

- **Instances.** The chain runs several coinage instances, each wrapping one external asset at one unit. The layer serves exactly one instance, named by its configuration (A3). A coin of another instance does not belong to this layer.
- **Calls** the layer submits: split a coin; transfer a coin; recycle a coin into a recycler entry; unload entries into coins; unload entries into an external asset; and load entries from an external asset. The contract call that adds an installation to the registry is not the layer's own. The core's `installation_registry` module makes it (below).
- **Origins** are the ways a transaction proves that it may act: as a coin, as an unload token (feeless, D1), or as an unpaid signed load.
- **Rings.** A ring is the anonymity set a recycler entry belongs to. It is addressed by index and revision, and a proof built against one revision does not verify against another. A ring is paged, and a member's position is reported within its page (B1 invariant 4).
- **Coin age.** A coin has an age, stored on chain. A transfer or a split gives each output the input's age plus one. An unload into coins creates its coins at age 1, so a coin the layer unloads already counts one step towards the limit. Past the chain's maximum coin age a coin can no longer be transferred or split, but it can still be recycled. The layer stops spending a coin earlier, at the age cutoff (A3).
- **A failed dispatch costs different things for different origins.** With a coin origin, the coin is returned and locked for a time; once the lock has expired, the same bytes can be included again while their window is still open. With a token origin, the token is lost and nothing is restored: the chain records the token as consumed when the attempt is included, whether or not its dispatch succeeds. An unpaid signed load never fails its dispatch in a valid block, because the runtime turns such a failure into an invalid transaction. Every component that decides about retries uses these facts (C2 invariants 2 and 3, D1).
- **What an effect leaves on chain.** A successful transaction consumes all its inputs and creates all its outputs in one step. A successful unload marks each alias it presents as unloaded. A failed unload paid with a free token, the only kind this layer submits (D1), leaves the aliases as they were; a failed unload that pays its fee from its own output changes them, which is one reason the layer does not use that origin. The chain does not check an unload's alias proofs or alias states when it validates the transaction, only when it dispatches it, so the layer checks that every alias it presents is not yet unloaded and not locked before it builds an unload (C2). Cleanup removes some of this again: a ring's entries and their alias states when the ring is cleaned up, and a token's consumption once its period is no longer accepted. So the absence of an entry, an alias state or a token's consumption proves nothing by itself (C2 invariant 2).

### The durability layer

The durability layer is a separate component, shared with every other domain that submits transactions: the durability engine of the TrUAPI core runtime [durability engine]. Its internals (submission, following an attempt, recovery passes, the search through finalized blocks, reorganisation handling) belong to it and are not specified here. In the durability layer's own terms, a record is a row of its ledger, identified by a `DurableTxId`; an operation is a group; registration is `execute_with` with a `DurableRequest::deferred_in`; a record's policy parameters are its `policy_params`; *waiting to be built* is `PendingSubmission`; *given up* is the failure `Abandoned`; a completion oracle is a `CompletionOracle` with its `PassScope`; and a rebuild policy is a `SubmissionPolicy`. This section specifies only the boundary: what the coinage layer relies on, and what it supplies.

**Domains.** The durability layer serves named domains, and each domain has exactly one chain, one completion oracle and one rebuild policy. The layer's own domain is `coinage`, on the People chain, which runs the coinage pallet. C2 defines it. The write that registers an installation has a domain of its own, `installation-registry`, on Asset Hub, which the core's `installation_registry` module defines (F4 invariant 4).

**How the core wires them.** The core creates the durability layer when the host starts the core's services (`start_core_services`). It first builds the list of domains, a `DurableRegistry`, by passing it through one function per domain; for the NFT domain that function is `with_scarcity_transfers`, for this layer it is C2's `with_coinage`, and for the registry it is `with_installation_registry`. The core then creates the durability layer from the list, and only after that starts this layer (G3), giving it the same `SharedLayerState` handle it gave `with_coinage` (C2). The list cannot change while the durability layer runs. The core calls `with_coinage` and `with_installation_registry` exactly when coinage is on (A3 `ChainConfig`).

Three obligations follow, which the core and the host must meet and nothing checks:
- The two domain names never change between releases, because the durability layer stores the name with every record.
- Coinage stays on at every start once the store holds a record of either domain. On a start without it, neither domain is listed, and the durability layer leaves their records untouched: nothing is lost, but no record is decided or built until a later start lists the domains again.
- The plug-ins can be called before this layer has started, so building waits behind a gate that G3 opens (C2 invariant 6, G3 invariant 5).

**What the durability layer offers.**
- **Registration.** One store transaction, which the durability layer opens and commits, registers one or more transactions of one domain under an operation. The layer always uses the form in which the records are planned inside that store transaction: a plan callback runs first and returns the policy parameters of each new record; the durability layer inserts one record per value, each *waiting to be built* with no bytes; then a registration callback receives the new records' identities, in the same order, and writes the coinage layer's rows (C1). Both callbacks run inside the store transaction, so they read exactly the state the registration commits against, and while it is open no other write runs (E3 invariant 1). They must be synchronous, must not wait for anything outside the store transaction, and must not call the durability layer. A refusal from either rolls everything back, the coinage layer's writes included. The layer never registers signed bytes: every attempt is built by the rebuild policy.
- **A record per transaction, never deleted.** Its status is one of *waiting to be built*, *submitted*, *succeeded on the best chain*, *succeeded finally*, or *failed* (expired, dispatch failed, rejected, or given up). Only *succeeded finally* and *failed* are stable. Statuses can be read and followed, for one record or for a whole operation.
- **Guarantees on those statuses.** A stable status never changes. *Succeeded finally* rests on a successful dispatch read in a finalized block, or on the completion oracle's proof at the finalized head. Each kind of failure rests on its own evidence: *expired*, on the window having closed with the attempt's absence proven, by the completion oracle at the finalized head, by reading every finalized block of the window, or by the chain's validation refusing the attempt before it was sent; *dispatch failed*, on the attempt's failed dispatch read in a finalized block; *rejected*, on the same refusal while the window is still open; *given up*, on the rebuild policy's decision. A failed transaction created nothing. Every transaction is mortal: valid from its birth block up to, but not including, its death block, which is the birth block plus its period. The period is a power of two from 4 to 65536, and for a period above 4096 the birth block's number modulo the period must be a multiple of the period divided by 4096. At most one attempt of a record is live at a time.
- **Retries through the domain's rebuild policy.** When an attempt is about to be recorded as expired, dispatch failed or rejected, the durability layer first asks the domain's rebuild policy whether to retry, giving it the record's policy parameters and the kind of failure. On yes, the same write records *waiting to be built* instead, so the failure is never visible, and the record keeps its identity. The durability layer asks the rebuild policy to build the records that are waiting, in rounds. For each record, the policy answers with the next attempt's signed bytes, gives the record up, which fails it, or does not answer, and the record keeps waiting. A record the policy does not answer is asked again 30 seconds later, or at once when a record of the same domain changes status. The policy can also name what a record waits for, by a *wait tag*. The record is then asked again as soon as the layer fires that tag. Before it rebuilds a record, the durability layer waits 5 seconds after the first attempt the policy built, doubling with each further attempt up to 600 seconds. It never stores signed bytes: an attempt that was live when the process stopped is decided from the chain, not sent again. **Nothing else retries.** When the rebuild policy gives a record up, the layer logs the kind of operation and the reason, and no component registers the same work again in the background. The user, the product or the next start of the layer can start it again. The sweeps of F2 are not retries. They look at what the wallet holds now, so a coin that is still due for recycling is taken again, and an entry that is still due for a rescue is tried again in the next token period.
- **Background execution.** The durability layer keeps running while any record is open, even with the application closed, where the platform allows it (F2 invariant 2). It calls the coinage layer's plug-ins in the background too, so the plug-ins, and the keys they sign with, must be available in the background.

**What this layer supplies (C2), for its domain.**
- **A completion oracle**: once per recovery pass, given the domain's submitted records and the pass's finalized and best heads, it answers for each record and each head two separate questions: does the chain prove that the transaction took effect, and does it prove that the transaction has not taken effect and cannot have done so and been undone since. *No* means only that there is no proof.
- **A rebuild policy**: it decides whether a failed attempt may be retried, and builds the bytes for the next attempt once the inputs are available. Every attempt consumes and creates exactly what was registered.

This boundary has two consequences for the rest of the document. **The layer never submits a transaction and never stores a status of its own.** Whether a coin is in use, spent or still arriving is derived from the durability layer's records and the coinage layer's rows (B1). **Registration is atomic**: a transaction never exists without the inputs it holds, and inputs are never held without their transaction.

### The core's shared modules

Other features of the core need some of the same work, so the layer uses these modules of the core [TrUAPI core] and has no copy of its own:

| Module | What the layer uses it for |
|---|---|
| `installation` | The installation identifier. The module creates it, stores it and keeps it registered. The NFT purses use the same identifier |
| `installation_registry` | Reading the installations the AccountDataStore contract lists, and writing a new one (F4 invariant 4). It also encrypts and decrypts the records, in the format A2 defines |
| `pgas_claims` | Claiming the PGAS that pays for that write |
| `gap_scan` | Reading the derived keys of a purse batch by batch until a run of empty keys ends the scan (F4) |
| `membership` | Reading a recycler ring from the members pallet: the ring's members and revision (E2), and where a key stands in its ring (F1) |

This document says where the layer calls a module. What the module does internally is not specified here.

## 2. How to read a component

Each component entry gives what the component **owns**, its interface, its **invariants**, and how it would be **verified**. The band says how much it costs to check the component:

| Band | Meaning |
|---|---|
| pure | Total function of its arguments. No state, no clock, no I/O. A `Snapshot` argument (B2) is one committed state that does not change, so reading it counts as reading an argument. |
| pure + clock | The same, with the current time as an argument. |
| stateful, effect-free | Owns state; performs no I/O. |
| pure decision with an effectful half | A pure decision plus a small part with effects; the entry states where the two divide. |
| effectful | Reaches the chain, the store, or the durability layer. |
| thin surface | Validates and delegates. Holds nothing durable; what it holds in memory, its entry lists under **Owns**. |

Nine components are pure or pure + clock: A1 to A5, B1, B3, D1 and E1. G1 is a thin surface over them. Three hold the coinage layer's durable state: B2, B4 and C1. The transactions' records and statuses belong to the durability layer. Four components are effectful: F1, F4, G2 and G3. Five more are split into a pure decision and a small effectful part: C2, E2, E3, F2 and F3. Three components hold state in memory only, which a restart discards: G1, G2 and G3.

**Notation.** Interfaces and data types are written in a notation that borrows Rust's syntax. The notation fixes meaning only: an implementation may be written in any language. Its constructs mean:
- `u8`, `u32`, `u64`, `u128`: unsigned integers of that many bits. `i8`: a signed 8-bit integer. `bool`: true or false. `[u8; N]`: exactly `N` bytes. `String`: UTF-8 text.
- `Vec<T>`: a sequence of values of type `T`. `Map<K, V>`: at most one value of type `V` for each key of type `K`. `(A, B)`: a pair. `()`: no value. `Option<T>`: a value of type `T`, or none. `Result<T, E>`: either a value of type `T` or an error of type `E`.
- `struct`: a record of named fields. `enum`: exactly one of the listed variants, each of which may carry fields. `X::V` names the variant `V` of `X`.
- `type X = T`: `X` is another name for `T`, used to say what a value means.
- `fn f(a: A) -> R`: an operation that takes an argument `a` of type `A` and returns a value of type `R`. `Stream<T>`: values of type `T` delivered over time, until the stream closes. Every open stream, whether a component serves it or follows it, is held in memory and ends at a restart. An entry's **Owns** lists only what a component holds beyond its open streams.
- `trait`: a set of operations that the caller supplies to the layer, for example a signer (G1 `TopUpSigner`).

Where a value of such a type is sent or stored as bytes, its encoding is SCALE [SCALE], which defines an encoding for each construct above. Names in square brackets, such as [SCALE], refer to section 8, which lists every external specification and implementation this document relies on.

## 3. Dependency order

A component may depend only on components above it.

```
A3 Chain parameters                              (root: depends on nothing)
 ├── A1 Denominations
 ├── A2 Namespace
 ├── A4 Privacy policy
 └── A5 Split planning  ◀── A1          ⟦ algorithm is a black box ⟧
          │
          ▼
D1 Unload-token supply  ◀── A3
          │
          ▼
B1 Asset classification  ◀── A4
          │
          ▼
B3 Selection  ──────── invokes A5 to decide reshaping ────────┐
          │                                                   │
          ▼                                                   │
B2 The ledger  ◀──────────────────────────────────────────────┘
          │
          ▼
B4 Operation model
          │
          ▼
E1 Planning    E2 Assembly  ◀── A2, A3
          │
          ▼
C1 Registration  ═══════▶  ⟦ durability layer: records and statuses ⟧
          │                              ║ asks
          ▼                              ▼
C2 Durability plug-ins: completion oracle, rebuild policy  ◀── E2 to build
          │
          ▼
E3 Operation start
          │
          ▼
F1 Observation    F2 Maintenance    F3 Offload steps     F4 Reconstruction
                  │
                  ▼
G1 Primitive API    G2 Subscriptions    G3 Initialization
```

Reading a fact that another component stored does not count as a dependency. Only calling a component does.

Two parts of the diagram have internals specified elsewhere, and they differ in kind. The durability layer is a *service the coinage layer registers with*: it holds the records, has effects of its own, and calls back into C2. This document specifies its boundary (§1) but not its internals. Split planning (A5) is a *pure function inside the coinage layer*; only its algorithm is specified elsewhere.

## 4. Component catalogue

### Band A — Vocabulary and value arithmetic
*Pure and stateless. A1, A2 and A3 define the vocabulary the rest of the document uses: values, keys and chain parameters. A4 and A5 make decisions that need no state.*

---

#### A1 · Denominations

**Owns** nothing. **Band:** pure.

A coin is worth `2^e` cents for an integer **exponent** `e`. A **cent** is the unit of the one coinage instance the layer serves (A3). The chain fixes the legal range of exponents, which `ChainParams` carries (A3), and the layer uses only its non-negative part: currently 0 to 14, so the smallest coin is 1 cent and the largest is 16,384 cents. An **amount** is a whole number of cents.

```rust
fn value(exponent: Exponent) -> Amount;                                     // 2^exponent cents
fn denominations(amount: Amount, params: ChainParams) -> Vec<Exponent>;      // the fewest coins, largest first
fn exponent(chain_value: i8, params: ChainParams) -> Option<Exponent>;       // None: negative, or outside the legal range
```

- **`value`** is `2^exponent` cents. Sums of values, such as a purse's total, are exact.
- **`denominations`** returns the coins that make up `amount` with the fewest coins, which is one multiset only. Let `m` be the largest legal exponent (A3). The result is `amount / 2^m` coins of exponent `m` (integer division), followed by one coin for each bit that is set in the remainder `amount mod 2^m`, largest first. An amount of zero gives no coins. B3 and E1 use it wherever an amount has to become coins, so the result must be the same in every implementation (P4).
- **`exponent`** turns the signed exponent the chain stores in a coin into an `Exponent`. It returns none for a negative exponent or one outside the legal range (invariant 1). F1 applies it to every coin value it reads. A coin whose value gives none is not a coin of this layer, so an import leaves it where it is (G1 invariant 5).

**Invariants**
1. The chain's exponent type is signed and allows coins smaller than a cent, but this layer does not use such coins (§6). The layer never creates a coin with a negative exponent, and `exponent` refuses one when a coin value is read. It does not round such a coin's value down, because that would silently misstate a balance.

**Verified by** round-tripping `denominations` against summation over the legal range, by fixed vectors for `denominations` at the boundaries of the range, and by checking that `exponent` refuses every negative and every out-of-range value.

---

#### A2 · Namespace

**Owns** nothing. **Band:** pure. A2 defines the derivation paths and computes keys from them. It also defines the format of the installation registry's records, which the core's `installation_registry` module reads and writes (§1). It stores nothing: the core's `installation` module stores which installation is current, and the other installations of the seed are published on chain (F4).

Every coin account and every recycler-entry key is derived from the user's recovery phrase. A key is identified by a tree and three values:

- **purse**: one isolated balance, a `u32`. The main purse has the reserved identifier `u32::MAX`; other purses count up from zero, so no assigned identifier can equal the main purse's. The same purse identifier can appear under several installations: a purse found after a reinstall keeps its identifier, and its new coins are allocated under the current installation (B2 invariant 5).
- **installation**: a random 32-byte value, created when the core starts with coinage on and its store names no installation (G3 invariant 3). The reason it exists is explained below, under *Why installations exist*.
- **item**: the index within one `(purse, installation)`, a `u32`.

There are two trees with separate roots, so that reconstruction can walk each tree without deriving keys that could only belong to the other. There is also one account outside both trees, for the installation registry (F4 invariant 4):

```text
coins      //coinage //<purse> //<installation> /<item>             sr25519; the item junction is soft
entries    //coinage-ring-vrf //<purse> //<installation> //<item>   bandersnatch; every junction is hard
registry   //datastore                                              sr25519
```

`//` marks a hard junction and `/` a soft one. A soft junction derives the child from the parent key pair and is much cheaper to compute than a hard one. Reconstruction derives thousands of coin indices per purse, so for coins, deriving the item keys is the whole cost of a scan. Entry derivation is a keyed hash at every step, so a hard junction costs no more there.

```rust
type Entropy       = Vec<u8>;    // E: the BIP-39 entropy, 16 or 32 bytes
type EntrySeed     = [u8; 32];   // eₙ below: the seed of an entry's secret
type EntryKey      = [u8; 32];   // an entry's public member key, as a ring lists it

fn coin_key(e: Entropy, purse: PurseId, installation: InstallationId, item: u32) -> (CoinSecret, AccountId);
fn entry_key(e: Entropy, purse: PurseId, installation: InstallationId, item: u32) -> (EntrySeed, EntryKey);
```

- **`coin_key`** computes the key of the coin path `//coinage//<purse>//<installation>/<item>` by the rules below, and returns the coin secret and the coin's account, which is its public key. The scalar half of the secret and the account are the same on every call. The nonce half differs between calls, because the rules do not fix the nonce of a soft-derived key.
- **`entry_key`** computes the seed `eₙ` of the entry path `//coinage-ring-vrf//<purse>//<installation>//<item>` and the entry's public member key, the public key of the secret that `eₙ` gives. Both are the same on every call.

The key operations take `E` itself. The host supplies `E` through the `Seed` interface given to `start` (G1 `Interfaces`), G3 holds that interface for the running layer, and A2 keeps nothing. E2 uses these operations to sign, G1's export to hand out coin secrets, and F1 and F4 to name the accounts and member keys they read. The key of `//datastore` and the key of the registry's records are not A2's to compute. The core derives both for its `installation_registry` module (§1), by the rules below. No operation returns a key above a coin or an entry in the tree.

**The derivation, exactly.** Both shipped apps compute these rules. A2 invariant 1 holds only if every implementation computes exactly these rules.

*The entropy.* Everything starts from `E`, the BIP-39 [BIP-39] entropy the recovery phrase encodes: 16 bytes for 12 words, 32 bytes for 24. The phrase's checksum is not part of `E`.

*Chain codes.* Every junction has a 32-byte chain code, defined by the junction's value as follows:

| Junction value | Chain code |
|---|---|
| A name: `coinage`, `coinage-ring-vrf`, `datastore` | The SCALE [SCALE] encoding of the name as a `String`, followed by zero bytes up to 32 |
| A purse or an item | The SCALE encoding of the number as a `u64`, followed by zero bytes up to 32 |
| An installation | Its 32 bytes, unchanged |

For example, `coinage` is `1c 63 6f 69 6e 61 67 65` followed by 24 zero bytes, and the main purse `u32::MAX` is `ff ff ff ff` followed by 28 zero bytes.

Note: Substrate's `sp-core` library [sp-core] deviates from this definition for the installation. Its path parser reads a `0x…` segment as text and SCALE-encodes the string, which gives a different chain code. An implementation that builds the path as a string and parses it with `sp-core` therefore derives the wrong keys.

*sr25519: coins and the registry account.* sr25519 is Schnorr signatures over the ristretto255 group [RFC 9496]. Let `ℓ` be the order of the group and `B` its base point. An sr25519 secret key is a pair: a secret scalar `k` with `0 ≤ k < ℓ`, and a 32-byte nonce, which only seeds the randomness of signatures. The public key is `P = k·B`, encoded in 32 bytes as RFC 9496 specifies. A scalar is encoded in 32 bytes, little-endian.

The rules below use three operations:
- `SHA-512` [FIPS 180-4] and `PBKDF2-HMAC-SHA512` [RFC 8018].
- A Merlin transcript [Merlin]. `T = Transcript(label)` starts a transcript, `T.append(label, bytes)` absorbs bytes under a label, and `T.challenge(label, n)` outputs `n` bytes that depend on everything absorbed before. Labels are ASCII strings, and the operations are exactly those the Merlin specification defines. The derivation uses Merlin only as a hash function with labelled inputs. It is fixed because sr25519 key derivation is defined this way [schnorrkel], and the keys that the shipped apps already hold depend on it.
- `expand(m)`, which turns a 32-byte mini secret `m` into a secret key. Let `h = SHA-512(m)` and `a = h[0..32]`. Clamp `a` as Ed25519 clamps its secret scalar [RFC 8032, section 5.1.5]: clear the lowest three bits of `a[0]`, clear the highest bit of `a[31]` and set its second-highest bit. Read `a` as a little-endian integer; the secret scalar is `k = a / 8`, a division without remainder whose result is below `ℓ`. The nonce is `h[32..64]`.

The keys are then:
1. **The root.** The root mini secret `m₀` is the first 32 bytes of `PBKDF2-HMAC-SHA512(password = E, salt = "mnemonic", 2048 iterations)`. The root key is `expand(m₀)`.
2. **A hard junction** with chain code `c` computes the child's mini secret from the parent's secret scalar `k`: `T = Transcript("SchnorrRistrettoHDKD")`, then `T.append("sign-bytes", "")`, `T.append("chain-code", c)`, `T.append("secret-key", k)`, and `m = T.challenge("HDKD-hard", 32)`. The child key is `expand(m)`. The parent's nonce is not used.
3. **A soft junction** with chain code `c` adds a tweak to the parent's key: `T = Transcript("SchnorrRistrettoHDKD")`, then `T.append("sign-bytes", "")`, `T.append("chain-code", c)`, `T.append("public-key", P)`, and `s = T.challenge("HDKD-scalar", 64)`, read as a little-endian integer modulo `ℓ`. The child's secret scalar is `k + s mod ℓ`, and its public key is `P + s·B`. Anyone who knows `P` and `c` can compute the child's public key, without any secret. A soft-derived key has no mini secret.

The secret scalar and the public key of every key are fixed by these rules. The nonce of a soft-derived key is not: the reference implementation computes it from the parent's nonce, the parent's secret and fresh randomness, so it differs each time a coin key is derived. Every coin key is soft-derived, so the 32 nonce bytes of a coin secret differ between derivations, while its 32 scalar bytes do not.

The reference implementation of these rules is the `schnorrkel` library [schnorrkel]: step 2 is its `hard_derive_mini_secret_key` and step 3 its `derived_key_simple`, each with an empty extra input, and `expand` is its `Ed25519` expansion mode.

*Bandersnatch: entries.* An entry key is a key on the Bandersnatch curve, used for the ring proofs of the recycler [verifiable]. Bandersnatch keys have no derivation scheme of their own, so the entry's secret is computed from the entropy by hashing once per junction:
1. `e₀ = E`, the entropy itself, not `m₀`.
2. For each junction in order, `eᵢ₊₁ = BLAKE2b-256(key = chain code, message = eᵢ)`: keyed BLAKE2b with a 32-byte output [RFC 7693].
3. The entry's secret scalar is computed from the 32-byte seed `eₙ` by the function `Secret::from_seed` of the `ark-vrf` library, version 0.5.1, for the suite `Bandersnatch-SHA512-ELL2-v1` [ark-vrf]. No specification defines this function apart from that implementation, so the design pins its version. The Android app and this repository's core both reach it through the `verifiable` library's `new_secret`.


*The registry's records.* The installation registry (F4 invariant 4) is the shipped wallet's, so its record format is fixed by compatibility (§5). Each installation identifier is sealed with ChaCha20-Poly1305 [RFC 8439] as `nonce(12) ‖ ciphertext(32) ‖ tag(16)`, with no associated data. The key is `K = BLAKE2b-256("encryption", key = S)`, where `S` is the 64-byte `//datastore` sr25519 secret in the canonical layout: the secret scalar as 32 little-endian bytes, followed by the 32-byte nonce half of the secret. Both apps hash this form. The ed25519-compatible form, whose scalar is multiplied by 8, gives another key. The nonce is the first 12 bytes of `BLAKE2b-256("nonce" ‖ id, key = BLAKE2b-256("nonce-key", key = K))`, so registering one installation twice writes the same bytes. In each `BLAKE2b-256(m, key = k)`, `m` is the message, hashed as its ASCII bytes where it is a label, and `k` is BLAKE2b's key parameter. A record is read with the nonce it carries, so one that another platform sealed with a random nonce opens too. A record that does not open under `K` is not this seed's.

*Test vectors*, from the Android app's tests, for the phrase `bottom drive obey lake curtain smoke basket hold race lonely fit walk`:
- `//datastore` has the public key `0x82fde43d07766255566803c486f9427cfb7026328a3d87cddd34b362acbdb54d`.
- The coin of the main purse, installation `0x5a` repeated 32 times, item 7, has the public key `0x4eced11d18ac64e54559cc45eb79415ca66d9354e74394dc8729b69a0fbd9107`.

**Invariants**
1. The same recovery phrase, tree, purse, installation and item always give the same secret scalar and the same public key, by the rules above, in every implementation. The nonce of a coin secret is not covered, because the rules do not fix it.

**What it relies on.** The derivation paths are safe only if three conditions hold. A2 cannot check them itself; other components keep them:
- **No derived key is used twice** (P5). An item is never allocated twice within one `(purse, installation)`, not even after its purse is deleted (B2 invariant 4), and an installation identifier is never drawn twice (G3 invariant 3). This holds even after the coin or entry under a key has been spent. A spent coin's account may already have been shown to a payee, and a spent entry's key stays in a public ring list, so using the key again would link new activity to old activity. Purse identifiers do not need this rule. A caller keeps the purse identifier it was given and presents it again after a reinstall. This reuses no key, because the installation comes below the purse in every path: purse 7 under one installation and purse 7 under another installation lead to different keys.
- **Allocation happens only in the current installation** (B2 invariant 4). The layer reads the other installations of the seed, and finds and spends their coins, but never allocates new items in them. What a reconstruction finds in another installation never advances a counter (F4).
- **The installation node's public key never leaves the layer** (P6): no primitive returns it (G1 invariant 5), nothing logs it (G3 invariant 6), and the registry publishes only the installation identifier (F4 invariant 4). Keeping this key private is what makes the soft junction for coin items safe, because recovering a parent secret from a soft child's secret requires the parent's public key.

**Why installations exist.** The rule that no derived key is used twice must hold even after the local store is lost. A counter alone cannot guarantee that, because the counter is kept in the local store and is lost with it. After a reinstall on the same seed, allocation would restart at zero and re-derive items whose coin secrets were already handed to payees, which would give those payees keys to coins they do not own. A fresh random installation identifier puts the new instance's allocations in a namespace where nothing was allocated before, whatever its counter says. So the rule needs no record of how far the previous instance allocated; it needs only that the two installations' namespaces differ.

**Verified by** fixed derivation vectors for both trees; a property test that no two distinct `(purse, installation, item)` triples collide; and fixed vectors for the registry's records, including one sealed with a random nonce.

**Open question.** The safety of the soft junction for coin items rests on an argument, not on a proof, and this document records no review of the argument. By step 3, a coin's secret scalar is `k_coin = k_inst + s`, where `k_inst` is the installation node's secret scalar and the tweak `s` is computed from the coin's chain code and the installation node's public key `P_inst`. A payee who receives a coin secret learns `k_coin`. If the payee also knew `P_inst`, the payee could compute `s`, then `k_inst = k_coin − s`, and from `k_inst` the secret of every coin under that installation. The design's argument is that nobody outside the layer can learn `P_inst`. The layer never publishes it (the third condition above). It cannot be computed from the root public key, because the installation node lies below three hard junctions. And it cannot be computed from coin public keys or coin secrets, because each coin public key is `P_inst + s·B`, where `s` is itself a hash of `P_inst`. A cryptographer should review whether the argument holds against an attacker who holds the secrets of many coins under one installation, their public keys and their item numbers. If the argument fails, one coin secret exposes every coin under the same installation.

---

#### A3 · Chain parameters

**Owns** nothing. **Band:** pure. A3 is two data types and one function. `validate` checks the runtime the layer connects to against the layer's configuration and returns `ChainParams`, or rejects the runtime. A3 holds no value of either type; B2 stores the `ChainParams` from the last check that passed, and G3 gives them out. No component takes a chain limit, a call index or an origin index from anywhere but `ChainParams`, so a runtime change can break only A3.

- **`ChainConfig`**: the per-network configuration, fixed when the layer is constructed. It gives the identifier of the coinage instance the layer serves. The runtime cannot say which of its instances that is, so the configuration must. It also gives every limit the runtime does not publish, among them the ring lifetime and the block time (below). And it gives the rescue margin (F2 invariant 1), the share of the allowance kept as the token reserve (D1 invariant 2), the fallback age cutoff (below), and how long a transaction stays valid together with the longest validity window the layer gives one (below).
- **`ChainParams`**: the validated parameters. Only `validate` produces a value of this type, so holding one means every check below passed. A value contains the configuration; the limits the runtime publishes; the instance's external asset and its `asset_unit`, the amount of the external asset in one cent, which is not zero; and the index of every call and origin the layer uses (§1, the chain).
- **`validate(runtime_description, instance_record, maximum_age, extension_version, config)`** → `ChainParams`, or `UnsupportedRuntime` naming the check that failed. G3 reads the runtime description, the record of the configured instance and the runtime's maximum coin age from the chain, and the extension version from the host, and calls it at connection, and again whenever F1 observes a new runtime version. If the chain has no instance with the configured identifier, there is no record, and `validate` fails.

The **limits** in `ChainParams` are: the legal exponent range, coins per split, entries per unload, entries per unpaid load (the batch a top-up's load may carry), entries per reload (the fresh entries one unload may load with its surplus, which the chain bounds by the per-split output cap), the recycler ring size, which is the same for every denomination, and the ring lifetime, the age cutoff, the unload-token period (D1), and the lock periods applied after a failure.

The **age cutoff** is the coin age from which the layer no longer spends a coin and only recycles it (B1, F2). It is two below the maximum coin age the runtime reports. `maximum_age` is none when the runtime reports no maximum or the read fails, and the cutoff is then the fallback `ChainConfig` gives, 14 in the shipped configuration. Both rules are the shipped wallet's (§5).

The **extension version** names the pipeline of transaction extensions a transaction is built with. The host maps each chain to one, and the core's extrinsic builder uses that mapping for every transaction, the layer's included. So the layer has no version of its own. `validate` looks for the coinage origins in the pipeline the host names, and fails when the host names none for the People chain or names one without them. Otherwise the error would appear only when the chain refuses the first transaction.

The **ring lifetime** is how long a full ring stays usable. The runtime does not publish it, so the core has one value for each network, chosen by the People chain's genesis hash: 365 days on Polkadot and 90 days everywhere else, also on a network the core does not know. If the rings of an unknown network live shorter than that, the rescue comes too late (P1). A change of the lifetime on chain needs a new version of the core.

The **block time** is 2 seconds, measured on Polkadot People over 10,000 blocks. The layer uses it wherever it compares a number of blocks with a time.

The **validity window** of a transaction covers two minutes after the best block, as on Android. The transaction is born at the finalized block, so the window also has to cover the blocks between the two. It is two minutes in blocks, plus that distance, plus 5 blocks, rounded up to a power of two because an era lasts that many blocks. That gives 128 blocks, or 256 when the finalized block is more than 63 blocks behind the best one. 256 blocks is the longest window the layer gives, and the most that a claim may have (invariant 2).

**Invariants**
1. Calls and origins are looked up **by name** in the runtime description, never by position. If a name is missing, `validate` fails. A reordered enumeration in the runtime therefore never makes the layer select a different call or origin.
2. If a limit the runtime publishes disagrees with the configured value, `validate` fails. A limit the runtime does not publish has no default in A3: `ChainConfig` must give it, and `validate` fails if it is missing. Among these are the values that guard the one way value can be lost (an entry's ring expiring). The age cutoff is the one limit whose read may fail without failing `validate`: it then takes the configured fallback (P12 states what that risks). The longest validity window must not exceed the protocol's maximum claim validity window (RFC deviations, gap 5), because a payer's reclaim waits only that long for a claim made in time. It must also be a power of two from 4 to 4096. The durability layer accepts longer periods (§1), but such a transaction can be born only at some block numbers, and so not always at the latest finalized block.
3. `validate` also checks four relations between values: that the exponent range is well formed; that **the per-split output cap exceeds the exponent range**, which A5 depends on; that the per-reload cap is at least the number of legal exponents, which F3 invariant 3 depends on (the per-unpaid-load cap may be smaller, because E1 cuts a top-up's load into batches of that size); and that the rescue margin exceeds one token period, the longest validity window and the engine's longest wait before rebuilding a record (§1), which P1 and P10 depend on.

**Verified by** checking each assumption against a live runtime's description, and by fixed vectors for every proof message and every identifier the layer derives rather than reads.

---
#### A4 · Privacy policy

**Owns** nothing; B2 stores the policy. **Band:** pure.

Coinage makes the user choose between privacy and availability: value held back longer is harder to link to its origin, and value that can be spent sooner is easier to use. The user makes this choice in their own settings; a product never makes it. This component is the form in which the choice reaches the layer: readiness rules, a recycle age, a cap, two permissions and a switch, carried as data. The user picks one of three presets (below), and the components read only the values, never a preset's name.

```rust
struct PrivacyPolicy(PolicyValues);         // built only by `new`, so every policy is valid
struct PolicyValues {
    ready_when: Vec<ReadyRule>,             // an entry is ready when any rule holds
    recycle_at: RecycleAge,
    max_unavailable_share: u8,              // percent of a purse's total, 0 to 100
    held_back_for_user: HeldBackSpend,      // a spend the user starts (Initiator::User)
    held_back_for_products: HeldBackSpend,  // a spend layer 2 makes for a product (Initiator::Product)
    move_through_recycler: bool,            // how rebalance and delete_purse move value (G1)
}
enum ReadyRule {
    RingFill(u8),                                // percent of the ring size
    SharedTime { time: Duration, members: u32 }, // time * members / unclaimed
}
enum RecycleAge { Age(u32), CutoffDividedBy(u32) }
enum HeldBackSpend { Never, AfterConfirmation, Always }
enum Initiator { User, Product }            // who asked for a spend (G1 export and offload)
enum PolicyError { NoReadyRule, PercentAbove100, ZeroDivisor }
enum PrivacyPreset { Fastest, Balanced, MostPrivate }   // the three presets below
struct ReadinessThresholds { ring_fill: u8, time: Duration, members: u32 }   // one preset's two rules
struct PrivacyThresholds { balanced: ReadinessThresholds, most_private: ReadinessThresholds }

fn new(values: PolicyValues) -> Result<PrivacyPolicy, PolicyError>;
fn values(policy: PrivacyPolicy) -> PolicyValues;
fn recycle_age(policy: PrivacyPolicy, params: ChainParams) -> u32;
fn policy(preset: PrivacyPreset, thresholds: PrivacyThresholds) -> PrivacyPolicy;   // the preset's column of the table below
```

- **`ready_when`**: when an entry counts as ready (B1), once its ring's root includes its key. An entry is ready when any rule holds. `RingFill(p)` holds when the root includes at least `p` percent of the recycler ring size A3 gives, rounded up. The pallet sizes the rings of every denomination alike, from its one `RecyclerRingExponent`. `SharedTime { time, members }` holds once `time * members / unclaimed` has passed since the entry's own key was first observed included in that root. `unclaimed` is the number of included members that no unload has marked yet. They are the members the entry can hide among, so the more of them there are, the shorter the wait. With 10 minutes and 8 members, an entry among 8 unclaimed members waits 10 minutes, and one among 32 waits 2.5 minutes. The time changes whenever the ring does, so it is computed when it is read. The rule does not hold while the number of unclaimed members is zero or was never read.
- **`recycle_at`**: the coin age from which the recycling sweep takes a coin, as far as the cap allows (B1 `coins_due_for_recycling`, F2). `Age(a)` is the age `a`. `CutoffDividedBy(d)` is the age cutoff (A3) divided by `d`, rounded down, and at least 1, so it follows the chain's maximum.
- **`max_unavailable_share`**: how much of a purse may be unavailable when the recycling sweep admits another coin (B1 `coins_due_for_recycling`).
- **`held_back_for_user`** and **`held_back_for_products`**: whether a spend may take held-back value (B1 `HeldBack`) when the value that is not held back does not cover it. The first applies to a spend the user starts, the second to a spend layer 2 makes for a product; the caller names which (G1 `export` and `offload`). `Never`: the spend does not take held-back value. `AfterConfirmation`: it takes held-back value only once the user has confirmed it; without the confirmation, `export` and `offload` fail with `NeedsConfirmation` and start nothing (E3, F3). `Always`: it takes held-back value without asking.
- **`move_through_recycler`**: whether `rebalance` and `delete_purse` move value through the recycler. Keys are derived under the purse, so these primitives move value with a transfer on chain. A direct transfer is immediate, but it links the two purses' coins for anyone who knows the accounts on one side, and layer 2's clearing references tell a receiving product those accounts. Through the recycler, the two purses' coins are not linked, at the cost of a privacy delay and recycler capacity.

- **`new`** refuses values with no readiness rule, with a percentage above 100 (the share or a ring percentage), or with a divisor of zero. It is the only way to build a policy from values, also when B2 reads the stored one, so every policy that exists can be applied. `ReadinessThresholds` checks its ring percentage in the same way when it is built, so a preset is always valid.
- **`recycle_age`** applies the first outer limit below: it resolves the stored `recycle_at` to an age that is at most the age cutoff in `params` (A3). The second outer limit, the token reserve, is applied by D1 and is not a field of the policy. Every component that needs the age reads it through `recycle_age`, so a runtime upgrade that lowers the cutoff takes effect without a stored change.

**The three presets** are the shipped wallet's settings, so the same choice does the same thing on every host (§5). A host that follows the shipped wallet offers these three. A fresh store starts with *Fastest* (G3 invariant 3). No code checks which preset the stored policy matches. The values of the readiness rules in the table are the defaults of `PrivacyThresholds`, which both wallets ship. The core can replace them with the values of its Remote Config, and applies the current ones whenever a preset is set.

| Field | Fastest | Balanced | Most private |
|---|---|---|---|
| `ready_when` | `RingFill(0)`: at once | `RingFill(20)`; or `SharedTime` of 10 minutes and 8 members | `RingFill(90)`; or `SharedTime` of 10 minutes and 16 members |
| `recycle_at` | `CutoffDividedBy(1)`: at the age cutoff | `CutoffDividedBy(3)` | `Age(1)` |
| `max_unavailable_share` | 0 | 20 | 100 |
| `held_back_for_user` | `AfterConfirmation` | `AfterConfirmation` | `Never` |
| `held_back_for_products` | `Always` | `AfterConfirmation` | `Never` |
| `move_through_recycler` | false | true | true |

The shipped wallet has one purse and no moves between purses, so it sets no value for `move_through_recycler`; the values above are this design's. One value differs from the shipped wallets: with *Most private*, they let a product spend held-back value after the user confirmed it. Here a product never can, so the balance it sees leaves that value out (layer 2, N2).

**Two limits are outside the policy**, and a caller cannot widen them:

1. **The age cutoff.** From the cutoff on, the layer does not spend a coin; it only recycles it (B1, F2). So no policy may postpone recycling past the cutoff, and `recycle_age` enforces this.
2. **The token reserve.** While the period's free unload tokens are no more than the reserve, the recycling sweep admits no coin, whatever the policy says (D1 invariant 2). The policy has no field for it.

**Invariants**
1. The policy is **data, not behaviour**. Every component that reads it (readiness and the recycling admission in B1, the recycling sweep in F2, held-back spending in E3 and F3, moves between purses in E1) has its own logic and differs only in the numbers it is given.
2. Limits the user cannot influence are **not** exposed as policy. A setting that cannot be changed would mislead the user. The order in which selection tries its strategies is one of them: it is fixed by who asked for the spend (B3 invariant 2).

**Verified by** checking each preset against the shipped wallet's behaviour on the same holdings, that each preset is expressible as parameters with no special cases downstream, that `recycle_age` never exceeds the age cutoff, and that a policy change alters classification without changing a record.

---

#### A5 · Split planning

**Owns** nothing. **Band:** pure.

Coinage can split coins but never merge them, so an amount that no subset of held coins sums to can only be reached by splitting coins first. This component decides which coins to split and how. How the plan is found is not specified: any algorithm that returns the plan defined below conforms, and the layer depends only on the contract. One such algorithm is described in two places: an [intuitive explanation](https://github.com/paritytech/host-coinage-design/blob/main/intuitive-split-algo.md), and a [rigorous treatment with correctness proofs](https://github.com/paritytech/host-coinage-design/blob/main/formal-split-algo.md).

```rust
struct Split { consume: Exponent, produce: Vec<Exponent> }   // split one coin of `consume` into coins of these exponents

fn plan_splits(amount: Amount, coins: Vec<Exponent>, params: ChainParams) -> Option<Vec<Split>>;   // None: not coverable
```

- **`plan_splits`** takes the amount, the exponents of the coins that may be split, and the chain parameters, which give the legal exponent range and the per-split output cap (A3). It returns the one plan the contract below defines, or none when no plan exists.

The planner receives exponents, never records: a split names the exponent of the coin it consumes, not a coin. B3 chooses which coin of that exponent is consumed, so record identity is decided in one place only.

**The contract**
1. **Conservation.** Each split's outputs sum in value to its input.
2. **Sufficiency.** After the plan is applied, some subset of the resulting coins sums exactly to `amount`. This is the only property the layer needs for correctness.
3. **Independence.** The splits consume distinct coins, and **no split's input is another split's output**, so they can all be submitted at once. This is why a payment that reshapes coins creates no dependencies between its transactions and needs no ordering.
4. **Boundedness.** Outputs per split never exceed the chain's cap, and the number of splits is bounded by the exponent range alone.
5. **Determinism.** The plan is fully defined, so every implementation returns the same plan for the same amount, coins and parameters. Let `m` be the largest legal exponent (A1), and for each exponent `j` from 1 to `m` let `below(j)` be the total value of the coins whose exponent is less than `j`. Exponent `j` is **forced** when `amount mod 2^j` exceeds `below(j)`. Every coin of exponent `j` or more is a multiple of `2^j`, so the coins below `j` must pay `amount mod 2^j` on their own; when they are worth less, some coin of exponent `j` or more has to be split. A **run** is a maximal set of consecutive forced exponents. The plan has one split for each run and no other splits, listed in ascending order of the exponent they consume. The split for the run from exponent `a` to exponent `b` consumes one coin of exponent `b` and produces two coins of exponent `a - 1` and one coin of each exponent from `a` to `b - 1`, listed in ascending order. When no exponent is forced, the plan is empty. The [rigorous treatment](https://github.com/paritytech/host-coinage-design/blob/main/formal-split-algo.md) proves that there is a coin of exponent `b` for every run, and that no plan creates fewer new coins (Theorems A and B), so contract 6 holds. The case of equality in the proof of Theorem A also shows that every plan creating that few coins has at least one split per run, and that the only one with exactly one split per run is this plan.
6. **Minimality.** No other plan creates fewer new coins. This is a *quality* guarantee, kept separate from correctness on purpose: a sufficient but wasteful plan is still correct, and this separation is what makes the planner replaceable.

**What it relies on.** First, that `amount` does not exceed the total value of `coins`; B3 ensures this. Under that precondition *not coverable* is never returned: taking whole coins, largest first, until the next coin would overshoot, and splitting that coin into `2^(k-1), …, 2^0, 2^0`, reaches any amount with one level of splits within the cap. B3 invariant 4 relies on this. Second, that the chain's per-split output cap exceeds the exponent range (A3 invariant 3). Without it, a plan could need a split of another split's output, and independence would no longer hold. Third, that the caller applies the plan exactly as returned: not merged to save a transaction, not reordered, and not replaced by a similar shape, because every property above holds only for the exact plan (B3 invariant 3).

**A deliberate trade-off.** Minimising coins is not the same as minimising transactions: a heuristic that splits a single coin always costs one transaction, while an optimal plan may use several. The layer takes the optimal plan for two reasons. The splits are independent, so they are submitted in one round rather than one after another. And every extra coin has a lasting cost: it occupies an account, ages toward the age cutoff, and may need reshaping later. A transaction is paid for only once.

**Verified by** checking conservation and sufficiency on generated holdings, that no split consumes another's output, the coin count against an independent optimum on exhaustive small cases, and fixed vectors for which of several minimal plans is returned.

---

### Band B — The ledger
*B2 and B4 hold the coinage layer's own durable state; B1 and B3 are pure functions over it. C1 holds the rest of the durable state (band C). An **operation** is one request, by a caller or by the layer itself, such as a payment, a top-up or a sweep. One operation may need several chain transactions to finish.*

---

#### B1 · Asset classification

**Owns** nothing; it classifies the coins and entries of a purse. **Band:** pure + clock.

A **coin** is a chain account holding one denomination. A **recycler entry** is a key placed in a ring. An entry can later be unloaded back into coins or into an external asset.

```rust
enum CoinClass  { Exported, Void, Spent, InUse(OpKey), Available, Gone, Minting }
enum EntryClass { Void, Consumed, InUse(OpKey), UnloadedElsewhere, Expired, Minting, Available }
enum AssetClass { Coin(CoinClass), Entry(EntryClass) }

enum Observed { UpToDate, Stale }        // whether the chain has reported on the asset, below; an asset that was never observed has none

enum HeldBack { MinimumWait, RingBelowThreshold, RecycleDue }      // the policy keeps it back, to gain privacy
enum Arriving { NeverObserved, Minting, Locked, NotIncluded, RescueMargin, AgeCutoff }   // it cannot be spent yet, whatever the policy says
enum Selectability {
    Now,                        // selectable at `now`
    HeldBack(HeldBack),
    Arriving(Arriving),
    Never,                      // in no bucket: in use, spent, void, exported, expired, consumed, gone, unloaded elsewhere
}

struct AssetState { class: AssetClass, selectability: Selectability }
struct ClassifiedAsset { record: AssetRecord, state: AssetState }

struct WalletFacts {              // what the state of a wallet's assets is computed from
    view: Snapshot,
    quota: Option<UnloadQuota>,   // the unload quota of the current period from D1's tracker; none while it is not known
    now: Time,
    params: ChainParams,
}
fn classify_purse(facts: WalletFacts, purse: PurseId) -> Vec<ClassifiedAsset>;
fn coins_due_for_recycling(facts: WalletFacts, purse: PurseId) -> Vec<Asset>;
fn export_status(coin: Asset, view: Snapshot) -> Option<ExportStatus>;   // G1's type; none for a coin without a disclosure mark
```

- **`classify_purse`** computes the state of every asset of a purse from its `WalletFacts`: the facts in the table below, all read from the snapshot `view`, the time `now`, D1's `quota`, and `params`, which give the age cutoff, the ring size and the rescue margin (A3). It reads the stored policy (A4) from the same snapshot, and it stores nothing. It works on a whole purse, because which coins are due for recycling depends on everything the purse holds. It first computes each state as if no coin were due, takes the due coins from these states, and then marks them. Asking for one asset at a time would repeat that calculation for each coin. B2's `balance` puts an asset into a bucket by its `selectability`, and B3 selects by it. C2's `prepare` judges an input by a rule of its own (C2 invariant 5). A coin a peer sent is not one of this layer's assets, so no purse contains it.
- **`export_status`** computes what became of a coin that was handed out, by the table of export statuses below. G2 reports it. A coin of an export that was given up has lost its mark, so it has no status.
- **`coins_due_for_recycling`** returns the coins of `purse` that the recycling sweep takes now (F2), and in that order. It returns none while D1's `is_running_low` holds for `quota` (D1 invariant 2). Otherwise it walks the purse's coins of class `Available` whose observed age is at least A4's `recycle_age`, oldest first, ties broken by installation and index. It admits a coin while the *unavailable value* is below `max_unavailable_share` percent of the *purse total*, and each admitted coin adds its value to the unavailable value, so the last coin admitted may take the unavailable value past the cap. The purse total is the value of every coin and entry of the purse that the `Never` row of the table below does not cover. The unavailable value starts as the value of the purse's coins of class `Minting`, plus its entries that are neither selectable now nor covered by the `Never` row. None of these values depends on a coin's selectability, so `coins_due_for_recycling` does not depend on itself. A coin at the age cutoff is walked like any other; F2 recycles it whether or not it is admitted.

**No asset has a stored status.** An asset's state is computed from facts that each have one owner, all read from one snapshot:

| Fact | Owner |
|---|---|
| The transaction that creates it, and that transaction's status | The durability layer's record, with C1's output row (C1 `creator`) |
| A transaction that consumes it and has not failed, and its status | The same, with C1's input row (C1 `consumers`) |
| Whether its secret was handed out | B2's disclosure mark |
| What the best block last showed: present or not, its age, a lock, its ring | B2's observation, fed by F1 |
| The best block that first showed it, and when | The same |
| For an exported coin: whether a finalized block showed its claim | The same |
| For an entry: the instant its key was first observed included in its ring's root | B2 |

A stored status would be a second copy of these facts. Every event that changes one of the facts (a verdict, a reorganisation that withdraws a success, a rebuild, a failure that frees inputs, a restart) would have to update the copy in the same commit, on every code path. If one path missed it, a spent coin would stay spendable or a coin would stay locked for good.

A coin's class is the first line that applies:

```
Exported    its secret was handed out — see its export status below
Void        its creating transaction failed; the account was never funded
Spent       its consumer succeeded finally
InUse(op)   an input of a transaction that has not failed
Available   the best block shows it; nothing consumes it
Gone        the best block does not show it, a best block has shown it, and its creating transaction
            succeeded finally; or no transaction of this layer creates it
Minting     created by a transaction that has not failed; the best block does not show it, or shows
            a coin of another value or instance there and the transaction has not succeeded
```

The order decides the overlaps. For example, a coin still minting may already be an input of a reclaim, and then it classifies as `InUse`.

A coin counts as `Available` from the first best block that shows it, also while its minting is not final. If a reorganisation drops that block, the coin is `Minting` again. An export can hand out such a coin as it is. If the minting then fails for good, the payee holds a key to nothing and the payer's export reads *never minted*. The payer loses no value, because the inputs of the failed minting are free again. Both shipped wallets do the same.

A `Gone` coin was moved by somebody else who holds the seed, usually another device, or it was imported or found and is not on chain. A coin is `Gone` too when its creating transaction has succeeded, on the best chain or finally, and its account shows a coin of another instance (below). It counts nowhere, as in the shipped iOS wallet. The class is computed each time it is read, so a coin that a reorganisation brings back counts again.

A coin is selectable (`Now`) when it is `Available`, any chain lock on it has elapsed, its age is below the age cutoff (A3), and `coins_due_for_recycling` does not return it. The age matters because every use except recycling transfers or splits the coin. `Exported` is checked first, so a coin whose secret was handed out is never `Available` again, whatever happens to its transactions, and nothing selects it. An exported coin must be below the age cutoff when it is minted, including a coin that a split produces for the export, because the payee's claim is one more transfer.

**A coin a peer sent is not one of this layer's assets.** It has no index here (C1 invariant 6), it is only an input of its import, and it counts in no bucket. The import's outputs count like any other output. They count at the exponent observed on chain once they land, never at the value the sender declared. So an import reads its coins at the best block before it registers its claims, and E1 plans each output at its coin's observed exponent. An output whose coin is not on chain yet is the one asset whose denomination is not known when it is allocated. It is stored without an exponent, so it counts in no balance and nothing selects it. C2 sets the exponent from the read that shows the coin, right before it builds the claim, and leaves one that is set. A transfer keeps the exponent.

**The value of an own coin is what the chain shows at its account.** The payer of an import can take the coin away before the claim lands, and put another one at the same account. The claim then succeeds and moves the other one, because a transfer names no value. So once the transaction that creates an own coin has succeeded finally, F1 replaces the coin's exponent by the one that a best block shows (B2 `change_exponent`). It does so too for a coin that no transaction of this layer creates, which a scan has found. Before the final success nothing is replaced, because somebody else can have put a coin at the account, and C2's oracle takes a coin of the expected value there as proof that the transaction landed. A success on the best chain is not enough, because a reorganisation can withdraw it, and the replaced value would stay. While the account shows a coin of another value than the ledger has, our coin is still *minting*, with the expected value, and cannot be spent. That holds until F1 has replaced the exponent. Otherwise a sweep or a payment in between would spend a small coin as a large one. A coin that was handed out, or that a transaction of this layer holds, keeps its exponent. Its payee or a stranger can have put another coin at the account, and refunds and the oracle count with the value that was handed out or spent. When the account shows a coin of another instance after a success, on the best chain or finally, the expected coin will never come: it is *gone* and counts in no bucket. An import ends only once the exponent of each moved coin equals the observed one, or a coin of another instance is there (B4).

**An exported coin is still observed.** Once its secret has been handed out, it is never selectable again (C1 invariant 4). But the layer keeps observing its account until the coin has either been claimed or come back. The sender needs to know whether the payee claimed it, and only an unclaimed coin is worth reclaiming. Its export status is one of:

| Status | Meaning |
|---|---|
| Not yet minted | The transaction creating it is not final and has not failed. A best block may already show the coin |
| Awaiting the payee | Its minting is final, and nobody has moved it. Also while no best block has shown it yet, and while a reclaim of it is under way or has failed |
| Claimed | A best block has shown it, and the best block does not show it any more, or its claim is final under the rule below |
| Reclaimed | Moved back by this layer's reclaim. Final once the reclaim is stable |
| Never minted | The transaction creating it failed. The secret controls nothing |

**A claim is final** when the coin's minting is final and a finalized block at or above the minting's block shows the coin absent. When the minting's block is not known, the best block that first showed the coin takes its place. When neither is known, the claim is never final. A coin that was minted and claimed while the application was closed is claimed for good by this rule, although no best block has shown it to F1. While a transaction of this layer takes the coin back, no claim becomes final. Until the claim is final, a reorganisation can bring the coin back, and its status is then *awaiting the payee* again. The layer does not look for the transaction that took the coin, because that would need a search through old blocks and nothing depends on the answer.

An entry's class is the first line that applies:

```
Void                its creating transaction failed
Consumed            its consumer succeeded finally
InUse(op)           an input of a transaction that has not failed
UnloadedElsewhere   the chain marks its alias as unloaded
Expired             its ring reached its end; or no transaction of this layer creates it, or its creating
                    transaction succeeded finally after a best block had shown it, and it is not on chain
Minting             created by a transaction that has not failed; the best block does not show it
Available           the best block shows it; nothing consumes it
```

`UnloadedElsewhere` means that the chain marks the entry's alias as unloaded although no transaction of this layer unloaded it. Another device on the same seed did. Such an entry counts nowhere, as in both shipped wallets.

An entry is **ready** when one of the policy's readiness rules holds (A4 `ready_when`): the ring's root includes enough members, **or** enough time has passed since this entry's key was first observed included in that root. So that instant is stored per entry (B2), and it starts again when the entry's ring index changes, and when the entry leaves its ring and comes back. The time an entry still has to wait by such a rule is its **minimum wait**. The time rule makes an entry in a small ring wait longer, because fewer members hide it. It does not make such an entry safe: in a ring with one unclaimed member left, *Balanced* makes the entry ready after 80 minutes by time alone, although nobody else hides it. Both shipped wallets accept this, so that value in a ring that never fills does not stay unavailable. The layer adds no random delay of its own: the shipped wallet has none, and the time rule is the one timing protection the policy sets.

An `Expired` entry counts in no bucket, and nothing selects it. The chain archives the entries of a ring that has reached the end of its life. Its value still exists there, but an unload with a free token no longer reaches it. Only a separate call can recover it, which a signed account has to pay for, and this layer does not make that call (§6). So for the user the value is out of reach.

An entry is selectable (`Now`) when all of these hold: it is `Available`, it is ready, its key is included in the ring root (invariant 4), any chain lock on it has elapsed, and its ring is not within the rescue margin of expiry (F2 invariant 1). An entry whose ring is within the rescue margin is left to the rescue sweep. In a ring that is closed to new members, an entry can no longer become ready by its ring filling, only by time. Until then it is held back, so only a spend that may take held-back value takes it (A4).

When an asset is not selectable now, `classify_purse` names the first condition that fails, and that condition decides between *held back* and *arriving*:

| Condition that fails | Selectability |
|---|---|
| Never observed | `Arriving(NeverObserved)` |
| Class `Minting`, or an entry whose key is in no ring yet | `Arriving(Minting)` |
| A chain lock has not elapsed | `Arriving(Locked)` |
| Entry in a ring, its key not yet included in the ring root | `Arriving(NotIncluded)` |
| Ring within the rescue margin | `Arriving(RescueMargin)` |
| Coin at or past the age cutoff | `Arriving(AgeCutoff)` |
| Coin returned by `coins_due_for_recycling` | `HeldBack(RecycleDue)` |
| No rule holds, and a time rule will hold at a known time | `HeldBack(MinimumWait)` |
| No rule holds, and none will by time alone: the ring is not full enough, and the number of its unclaimed members is zero or unknown | `HeldBack(RingBelowThreshold)` |
| Class `InUse`, `Spent`, `Void`, `Exported`, `Gone`, `Consumed`, `UnloadedElsewhere` or `Expired` | `Never` |

The `Arriving` rows are checked before the `HeldBack` rows, so a holding that fits both is *arriving* (B2). The free unload tokens play no part here: a ready entry is `Now` also when no token is left, and D1 refuses the operation that would need one.

A product cannot make a held-back entry spendable, and neither can the ring it is in. Besides time, only two parties can. The **rescue sweep** (F2) may unload any entry whose ring is about to expire, because otherwise only a paid call could recover its value. And the **user** may let a spend take held-back value, which trades anonymity for availability. That choice is a privacy preference like the others, so it arrives with the policy (A4 `held_back_for_user` and `held_back_for_products`), and `AfterConfirmation` asks the user each time. No primitive accepts a product's decision on it.

**Whether the chain has reported on an asset at all** is a fact of its own, for coins and entries alike:

```
Never observed ──▶ Up to date ⇄ Stale (reads have failed since the last value)
```

An asset has a stored observation only once a read of it has returned. So *never observed* cannot be mistaken for *absent*, and a lagging subscription cannot make an owned coin disappear from a balance. The observation does not hold the block of the last read, because nothing needs it, and a row that held it would change with every block.

**Invariants**
1. A coin or entry that was **never observed** has a state of its own, and is never read as zero. Its denomination is known locally, because the layer derived it; only the chain's confirmation is missing. An import's output is the exception: its value is the one of the peer's coin, and it has none until that coin was observed.
2. **An asset is in use exactly while it is an input of a transaction that has not failed**, and it is spent only once that transaction has succeeded finally. Nothing else holds an asset. The hold is the registration itself, so the hold is durable and survives a restart, and it ends by itself when the transaction fails for good. A failed attempt does not end the hold. While the rebuild policy allows another attempt, the durability layer returns the record to *waiting to be built* under the same identity, so its inputs stay `InUse`. Freeing them would let another transaction use them, and the runtime would refuse that transaction after an unload token was already spent building it. A success on the best chain does not settle anything either, because a reorganisation can withdraw the success and make the input unspent again.
3. Whether an asset is selectable is computed from the current time each time it is read, never stored as a flag. Three of an entry's five conditions change with the clock alone: the chain lock, the minimum wait inside readiness, and the rescue margin. So an entry can become selectable, or stop being selectable, without any chain event and without any record changing. Readiness is defined here, from stored observation, A4's thresholds and the current time, and it is computed when read. F1 stores only the facts that readiness is computed from. If readiness were computed once at observation and stored, an entry whose only remaining condition is the minimum wait would never become ready.
4. **An entry is selectable only once its key is included in its ring's root.** A ring is paged, and a member's position is reported within its page (§1). So the ring's included count is compared against `page × page_size + position`, not against the position alone. Comparing against the position alone reads a key that is not yet included as included; a proof built for it is then refused, and the rejection gives no reason.

**What it relies on.** The facts it classifies are read together from one committed state (B2 invariant 3), never from separate reads that could fall on both sides of a commit.

**Verified by** exhaustive tables: every combination of facts against its classification and selectability, including combinations that must not occur.

---
#### B2 · The ledger

**Owns** what only this layer knows about its purses and assets. **Band:** stateful, effect-free. That is:
- every purse's metadata and state, and every coin and entry's identity (purse, installation, index, kind, denomination);
- what the best block last showed for each asset, the best block that first showed each asset, the instant each entry's key was first observed included in its ring's root, and the highest finalized block F1 has seen;
- the secrets of the peer coins an import is claiming, until each claim has ended (G1 invariant 5);
- the derivation counters, the disclosure marks, and the counter for the ids of the layer's own operations (F2 invariant 3);
- which other installations of the seed are known and how far each has been scanned. The core's `installation` module, not B2, stores which installation is current (§1);
- the privacy policy (A4), and the chain parameters of the last check that passed (G3);
- the record of the import of a shipped app's wallet (below).

**The import.** A host app that ran a coinage engine of its own before it used this layer copies that engine's whole state into the store once, before the layer starts for the first time ([`native-interface.md`](native-interface.md) V3). One store transaction writes the app's installations with their counters and scans, its coins and entries, its disclosure marks, its privacy setting, and every transaction with its status, inputs, outputs and operation. The rows are the ones this layer would have written itself, so no other component treats an imported asset or transaction differently. The app's installation stays the current one, and allocation continues from the app's counters. Those are passed as fields of their own and never derived from the highest row, because an app may have allocated an index without keeping a row for it. B2 keeps one record of the import: the installation it was for, and when it ran (G3 invariant 8).

None of this state survives a wipe, and it is not meant to. A reconstruction finds the namespaces of the other installations through the **installation registry**, which is published on chain rather than held here (F4).

**How it is stored.** Each kind of fact has a table with plain columns, so it can be queried, and a row that could not exist is refused by the table. Coins and entries have one table each for what the chain showed. The tables name an asset by the SCALE encoding of `Asset`, and the settings, such as the policy, are SCALE-encoded values by name. The migration that creates the tables also creates the main purse, with its own time as the creation time. Nothing else has to run before the ledger can be used.

**What it does not own** is any asset's status. Whether an asset is in use or spent comes from the durability layer's records and C1's rows, and B1 computes it. **Three components divide what an operation touches, and no fact belongs to two of them:** B4 owns the operation's identity, C1 owns the rows that tie its transactions to the assets they consume and create, and B2 owns the purses' and assets' own facts.

```rust
trait Snapshot {}     // one committed state of the shared store, read-only; every read of B2, C1, B4 and
                      // the durability layer's record statuses can be asked of it, all from that one state

enum AssetKind { Coin, Entry }
struct AssetRecord { asset: Asset, exponent: Exponent }   // an asset whose exponent is not known yet has none (B1)

enum PurseState {
    Open,
    Deleting { drain_into: PurseId },    // G1 invariant 4: no new destination, no second deletion
    Closed { drained_into: PurseId },    // the record stays, so the identifier is not given out again
}
enum PurseOrigin {
    Inherent,     // the main purse, which every wallet has from the start
    Created,      // made by `create_purse` on this store; another installation may have given the identifier to another product
    Recovered,    // made by a reconstruction for value found under the identifier
}
struct PurseRecord { id: PurseId, name: String, created: Time, tag: Vec<u8>, state: PurseState, origin: PurseOrigin }

// what F1 reports; all reads of one call are at one block (F1 invariant 5)
struct BlockReads {
    at: HashAndNumber,
    finalized: u64,                              // the number of the finalized block at the time of the reads
    run: StackRun,                               // the run of the stack's chains that both blocks belong to
    coins: Map<Asset, Result<CoinRead, ReadFailed>>,       // a peer's coin is a coin too
    entries: Map<Asset, Result<EntryRead, ReadFailed>>,
}
struct ReadFailed;                               // the read did not return (invariant 6); whoever made it logs the reason
enum CoinRead  { Absent, Present(CoinOnChain), OtherInstance }   // OtherInstance: a coin of another coinage instance (§1)
enum EntryRead { Absent, Onboarding, Suspended, Unloaded(EntryOnChain), Included(EntryOnChain) }   // Unloaded: the chain marks its alias
struct FirstSeen { block: u64, at: Time }        // the best block that first showed the asset
struct Observation<Read> {                       // what is stored about an asset once a read of it has returned
    value: Read,                                 // the last value read
    observed: Observed,                          // B1: whether reads have failed since
    first_seen: Option<FirstSeen>,
}
struct EntryObservation {
    observation: Observation<EntryRead>,
    included_at: Option<Time>,                   // when the entry's key was first seen included in its ring's root
}
struct FoundAssets { at: HashAndNumber, coins: Vec<(Asset, CoinOnChain)>, entries: Vec<(AssetRecord, EntryRead)> }   // F4: what a scan read at one block
struct CoinOnChain { exponent: Exponent, age: u32, locked_until: Option<Time> }
struct EntryOnChain {
    ring: u32, revision: u32, page: u32, position: u32,     // §1: a position is reported within its page
    members: u32, included: u32, closed: bool, expires_at: Option<Time>,   // expires_at: once the ring is closed
    locked_until: Option<Time>,
    unloaded: Option<u32>,      // aliases an unload marked in the ring; none when the runtime keeps no count or the read failed
}

enum Disclosure { Uncommitted, Committed { claimed_at: Option<Time> } }   // claimed_at: when the payee's claim of the coin became final
struct KnownInstallation { id: InstallationId, first_scan_done: bool }   // F4

// purses (all writes run inside a store transaction of the caller)
fn create_purse(txn: StoreTxn, name: String, tag: Vec<u8>, now: Time) -> PurseId;
fn purse(id: PurseId) -> Option<PurseRecord>;
fn purses() -> Vec<PurseRecord>;
fn begin_delete(txn: StoreTxn, purse: PurseId, drain_into: PurseId) -> Result<(), PurseDeletionError>;
fn close_purse(txn: StoreTxn, purse: PurseId);
fn resolve_purse(purse: PurseId) -> PurseId;

// assets
fn allocate(txn: StoreTxn, purse: PurseId, kind: AssetKind, outputs: Vec<Option<Exponent>>) -> Vec<Asset>;
fn set_missing_exponent(txn: StoreTxn, asset: Asset, exponent: Exponent);   // C2, for the output of an import
fn change_exponent(txn: StoreTxn, coin: Asset, exponent: Exponent);        // F1, when the chain shows another one (B1)
fn record_found_assets(txn: StoreTxn, found: FoundAssets, now: Time);        // F4
fn asset(asset: Asset) -> Option<AssetRecord>;
fn assets(purse: PurseId) -> Vec<AssetRecord>;                    // under every known installation (invariant 5)
fn record_observations(txn: StoreTxn, reads: BlockReads, now: Time);
fn coin_observation(coin: Asset) -> Option<Observation<CoinRead>>;     // none: never observed
fn entry_observation(entry: Asset) -> Option<EntryObservation>;
fn record_final_claims(txn: StoreTxn, coins: Vec<Asset>, now: Time);   // F1: exported coins whose claim is final (B1)
fn claimed_at(coin: Asset) -> Option<Time>;                       // when that was recorded

// secrets of peer coins being imported
fn store_peer_secrets(txn: StoreTxn, claim: OpKey, coins: Vec<PeerCoin>);
fn read_peer_secret(claim: OpKey, coin: AccountId) -> Option<CoinSecret>;
fn stored_peer_claims() -> Vec<(OpKey, AccountId)>;               // every claim whose secret is stored
fn delete_peer_secrets(txn: StoreTxn, ended: Vec<(OpKey, AccountId)>);

// disclosure marks
fn mark_disclosed(txn: StoreTxn, assets: Vec<Asset>) -> Result<(), MarkError>;   // AssetTaken: the asset is already marked or held
fn commit_marks(txn: StoreTxn, assets: Vec<Asset>);
fn delete_uncommitted_marks(txn: StoreTxn, assets: Vec<Asset>);          // uncommitted marks only
fn uncommitted_assets() -> Vec<Asset>;
fn disclosure(asset: Asset) -> Option<Disclosure>;

// installations, policy, ids
fn add_installations(txn: StoreTxn, listed: Vec<InstallationId>);
fn known_installations() -> Vec<KnownInstallation>;           // the other installations of the seed, without the current one
fn unscanned_installations() -> Vec<InstallationId>;          // those of them whose first scan has not finished
fn read_scan_progress(installation: InstallationId, purse: PurseId) -> IndexSpaceProgress;   // `gap_scan` module (§1)
fn save_scan_position(txn: StoreTxn, installation: InstallationId, purse: PurseId, position: ScanPosition);   // F4; ScanPosition: the core's `gap_scan` module (§1)
fn finish_scans(txn: StoreTxn, installations: Vec<InstallationId>);
fn create_recovered_purse(txn: StoreTxn, purse: PurseId, now: Time);
fn set_policy(txn: StoreTxn, policy: PrivacyPolicy);
fn policy() -> PrivacyPolicy;
fn next_operation_id(txn: StoreTxn) -> [u8; 32];

// reads for others
fn balance(facts: WalletFacts, purse: PurseId) -> Balance;     // B1's WalletFacts, G1's type
fn holdings(facts: WalletFacts, purse: PurseId) -> Holdings;   // G1's type
fn snapshot() -> Snapshot;
```

An operation that takes neither a `Snapshot` nor a `StoreTxn`, here and in B4 and C1, reads the latest committed state.

- **`create_purse`** allocates the identifier one past the largest product purse identifier in the purse table. A closed purse keeps its row there, and an asset is only stored under a purse that has a row, so no used identifier comes back. A reconstruction therefore creates a missing purse in the store transaction that records what it found there. G1 calls it only once a reconstruction has looked for earlier purses (G1 `create_purse`). It records, in the same commit as the purse, the name, the creation time and `tag`, with state `Open`. The `tag` is opaque bytes that this layer stores and returns but never reads. The caller uses it to attach something this layer has no concept of, namely the product that created the purse.
- **`purse`** / **`purses`** return stored metadata and state. G1's `query_purse` and `list_purses` add the balance and show only purses that are not closed.
- **`begin_delete`** moves an open product purse to `Deleting { drain_into }`. It fails with `MainPurse` for the main purse, `DeletionOpen` if the purse is already `Deleting`, and `PurseNotFound` if the purse, or `drain_into`, is not `Open`, or if `drain_into` is the purse itself. **`close_purse`** moves a `Deleting` purse to `Closed` and keeps its row, so `resolve_purse` still finds the target; G1 calls it once the conditions of G1 invariant 4 hold.
- **`resolve_purse`** returns the purse itself while it is `Open`, and otherwise follows `drain_into` until it reaches an open purse (invariant 7). Every component that places value in a purse resolves it first: K-flows of layer 2, reclaims and refunds.
- **`allocate`** records one fresh asset per output in `purse` under the current installation, at the next indices, with the output's exponent, and returns them in order (invariant 4). The output of an import gets no exponent when no block has shown its coin yet (B1). `asset`, `assets` and everything built on them return only assets with an exponent. **`set_missing_exponent`** sets the exponent of such an output and leaves one that is set. **`change_exponent`** replaces the exponent of an own coin by the one that the chain shows (B1). E3 calls `allocate` in step 1. **`record_found_assets`** records assets a reconstruction found, under their own installation and with the values the scan read, so they count before the next block is observed. An asset whose exponent B2 already knows keeps what is stored for it. It places them by invariant 5, creates the purse when the store has none for it, and advances no counter.
- **`store_peer_secrets`** stores the secrets of the peer coins an import claims, each under the operation that claims it; E3 calls it in the import's registration. **`read_peer_secret`** returns the secret stored for one claim and one coin account, which C2's `prepare` passes to E2 to sign the claim. **`stored_peer_claims`** lists the claims whose secrets are stored, and **`delete_peer_secrets`** deletes the entries of those that have ended; F2 calls both (G1 invariant 5). A second claim of the same coin has an entry of its own, so the end of an old claim never deletes the key of a new one.
- **`asset`** / **`assets`** read asset identities and exponents. `assets` returns the assets of a purse under every known installation (invariant 5).
- **`record_observations`** stores what F1 reported. A value replaces the stored one and makes the observation *up to date*. A failed read leaves the stored value and makes it *stale*; for an asset that was never observed it stores nothing. The last read wins, also when its block is lower than the last one, because a reorganisation can lead to a shorter chain. The ledger keeps the highest `finalized` it was given, together with its `run`. What is read below that block, in the same run, counts as a failed read (invariant 6). The first time a block shows an asset, `record_observations` records that block and `now` as its `FirstSeen`. The first time an entry's key is seen included in its ring's root, its inclusion instant is set to `now`. A read that does not show the entry in the ring of the stored value clears the instant. An entry's read carries its ring's unloaded count, which `holdings` reads. A row is written only when it differs from the stored one, so a block that changes nothing for the wallet writes no observation and wakes nobody who observes the tables. **`record_final_claims`** stores that the claim of an exported coin is final, and F1 does not read that coin again.
- **`mark_disclosed`** writes uncommitted marks. For a coin an export hands out as it is, which no registration holds, it refuses a coin that is already marked or held, in the same store transaction (invariant 2). **`commit_marks`** makes marks committed. **`delete_uncommitted_marks`** deletes uncommitted marks and leaves committed ones; G1's `release_export` and G3's start sequence (G3 invariant 5, using `uncommitted_assets`) call it.
- **`add_installations`** records installations that the registry lists (F4), and a known one keeps its scan progress. They are the *other installations* of the seed: those of other phones, and those of this phone before a reinstall. The current installation is left out, because B2 knows its assets. **`save_scan_position`** stores how far a scan of F4 has come, with one row for each installation and purse. **`finish_scans`** ends the scan of whole installations: their first scan is done, the next scan of their purses starts at index 0, and B2 remembers the furthest index that a finished scan has read. **`create_recovered_purse`** creates the purse in which F4 found value, unless the store has one with that identifier.
- **`set_policy`** replaces the stored policy; nothing stored changes with it (invariant 1). **`policy`** returns *Fastest* until one was stored. **`next_operation_id`** returns the next id from the counter for the layer's own operations.
- **`balance`** computes the three-way partition below from B1's `WalletFacts`. It takes each asset's bucket from B1's `selectability` and from nothing else. The quota among the facts is the last answer of D1's tracker. It only decides whether the recycling sweep takes coins, which are then held back.
- **`holdings`** returns `balance` together with one row per coin or entry of the purse that B1 does not classify `Never`, all from the same facts, so a screen that shows the balance and the rows never shows them disagreeing. A row's `ready` is B1's `Now`. A coin's `age` is the age the chain last showed. A coin is `batch_unloaded` when an unload of this layer created it (C1 `creator`) and its age is 1. `fungibility` is how much of a ring's anonymity the row hides in, as both shipped wallets compute it: `round(100 · (I² − U²) / (I · L))`, where `L` is the recycler ring size (A3), `I` the members the ring's root includes, and `U` the ring's unloaded count, clamped to `I`. It is zero when `I` is zero. For an entry it is the ring the entry was last observed in. For a coin, it is the ring of the unload the coin comes from, read from that unload's first input entry. The unload is found by following C1's `creator` back through splits, transfers and reclaims, so the change of a payment keeps the quality of its source coin. It is none for a coin that comes from no unload of this layer, and when the ring or its unloaded count is unknown.
- **`snapshot`** returns a consistent read-only view (invariant 3).

**Invariants**
1. **Nothing here duplicates a fact owned elsewhere.** B2 stores no asset status: no reservation flag and no spent flag. Conflicts between operations are excluded by C1's registration check, inside the same store transaction, instead of by keeping two copies of a status consistent. B2 does not store a classification either. Classifications are recomputed from the current records, because they depend on the current balance ratio and on the ages of other holdings. So a change of policy changes the classifications and requires no change to any stored record.
2. **A disclosure mark has two phases.** It is written *uncommitted* when an export reserves its coins. It becomes *committed* inside the store transaction in which the caller makes the secrets durable (G1 invariant 3). An export may hand out a coin as it is, with no transaction, and then no registration covers the coin. For such a coin, the mark is checked and written in one store transaction, so no other operation can select the coin in between. Every uncommitted mark is deleted at start (G3 invariant 5). A committed mark is never deleted.
3. The ledger serves a **consistent read-only snapshot** to a reader that is not the code changing it, because the durability layer's completion oracle needs one.
4. Allocation is monotonic per `(purse, installation)`, never reissues an index, and happens only in the current installation (A2). Every field that records what has been used is **append-only**: a known installation is never removed, a counter never decreases, and a committed mark is never removed.
5. **Value found after a reinstall goes back to the purse it was found under, and not to a new purse of somebody else.** A purse's assets are those under its identifier in every installation, the current one and the other ones a reconstruction scanned (F4). A purse that the store does not know becomes a purse of its own, named "Recovered purse N", and belongs to the user agent itself (`Root`), not to a product. There are two exceptions. When this installation has already given the identifier to a new purse, the found value goes to the main purse, because the new purse can belong to another caller. When the purse is closed, the found value goes to the purse it was drained into (`resolve_purse`). So a reinstall loses the record of which caller a purse belonged to. It never loses the assets, and the store that gave the identifier away never shows them to the new owner.
6. **A failed read never overwrites a stored value.** A read that did not return must not remove a coin from a balance as if the coin were absent. And a failed read of an unloaded count must not be taken as "nothing unloaded", which would overstate privacy, nor as a runtime that keeps no count. The read of the entry fails with it, so the stored count stays. A read at a best block below the highest finalized block the core has seen counts as failed too, because no reorganisation goes below that block, so only a node that is behind can report it. This holds within one run of the stack's chains. When the operator of a test network wipes them, the new chain starts at block zero, and the old height says nothing about it. Every other read replaces the stored value, whatever its height, so a reorganisation to a shorter chain shows at once.
7. **A purse's state only moves forward**, from `Open` to `Deleting` to `Closed`, and a purse is never reopened. A deletion's target is fixed when the deletion begins and is `Open` at that moment. So following targets never returns to a purse already passed, and `resolve_purse` always ends at an open purse.

**Balance** is a **three-way partition**: every holding is in exactly one bucket, and the three buckets sum to the purse total.

| Bucket | Contents |
|---|---|
| **Spendable** | Selectable now (B1 `Now`), under the stored policy (A4). Whether a free token is left to unload an entry does not matter here (D1) |
| **Held back** | B1 `HeldBack`: unavailable on purpose, to gain privacy: an entry no readiness rule holds for yet, and a coin the recycling sweep takes (B1 `coins_due_for_recycling`) |
| **Arriving** | B1 `Arriving`: unavailable, but not by the user's choice |

A holding that fits both *held back* and *arriving* is *arriving*. An asset held as an input (`InUse`) is in no bucket. Instead, the operation holding it counts through its outputs that land in this purse, and those outputs are *arriving* until a best block shows them. So a spend lowers the total at once, and a move or a payment's change is never counted twice. Assets B1 classifies `Never` are in no bucket.

A coin the recycling sweep takes is **held back** from the moment B1's `coins_due_for_recycling` returns it until the recycling holds it as an input; F2 starts that recycling at its next call. A coin old enough to recycle that the cap does not admit stays spendable. A coin at the age cutoff is *arriving*: no choice makes it spendable in a payment, and its value comes back as entries once it is recycled. Only an offload can use it earlier, because an offload recycles coins anyway (F3).

The balance is a partition rather than several overlapping sums, because which sum would apply depends on a policy the caller cannot see. The important distinction is between **held back and arriving**. Held back is value the user could have now by choosing a different policy. Arriving is value that no choice makes available sooner. A chain-locked coin is *arriving*: it becomes available without user action, and no setting shortens the wait.

**The balance never waits on a chain read.** It is computed from stored state, and any input that would need a fresh read uses the last stored value (B2 invariant 6), the chain parameters included (G3). Otherwise a lagging connection would delay the whole figure while one threshold is evaluated. A spend must lower the displayed number at once, whatever the connection is doing. Only the decisions about what may be selected wait for chain reads.

**Verified by** invariant checks after every operation sequence: no index reissued, no committed mark removed, no purse state moved backwards, balance equal to a direct projection over the facts, and a snapshot taken mid-mutation reflecting exactly one committed state.

---

#### B3 · Selection

**Owns** nothing. **Band:** pure + clock.

B3 decides which assets an operation should consume to produce a requested amount.

```rust
enum Want { Amount(Amount), Everything }        // Everything: a drain (G1 invariant 4)
enum Forms { Any, EntriesOnly }                  // EntriesOnly: an offload step (F3)
enum SpendKind { User, Product, PurseMove }      // who asked for the spend, or that it moves value between two purses
struct SelectRequest {
    purse: PurseId, want: Want, forms: Forms,
    kind: SpendKind,                             // fixes the order of the strategies (invariant 2)
    may_take_held_back: bool,                    // held-back inputs count as usable now (A4)
}

struct Selection {
    purse: PurseId,
    inputs: Vec<Asset>,                          // in the order chosen
    splits: Vec<CoinSplit>,                      // the coins to split (A5)
    outputs: Vec<Exponent>,                      // what is delivered: for the coins the denominations, for the entries only their sum counts (E1)
}
struct CoinSplit { coin: Asset, produce: Vec<Exponent> }   // the exponents of the coins it becomes
enum SelectError { ZeroAmount, InsufficientFunds { available: Amount }, NoUnloadToken }

fn select(facts: WalletFacts, request: SelectRequest) -> Result<Selection, SelectError>;
```

- **`select`** chooses inputs from `request.purse` (resolved by the caller with B2's `resolve_purse`), using each asset's classification (B1), the tokens that D1 counts, and A5's split plan. It returns the inputs, the splits to perform, and the denominations of the value delivered. The value of `inputs` covers `outputs` plus whatever the splits and unload groups keep as change, which E1 places back in the purse. It refuses an amount of zero with `ZeroAmount`, and fails with `InsufficientFunds` or `NoUnloadToken` only as invariant 4 says. `Everything` takes every asset of the purse that selection may take, and does not fail for lack of value. What it may not take yet is drained later, such as an asset still being minted or a coin at the age cutoff (G1 invariant 4). Export, rebalance and payments pass `Amount` and `Any`; a drain passes `Everything` and `Any`; an offload's unload passes `EntriesOnly`. The sweeps (F2) and an offload's recycle phase choose their inputs themselves and do not call `select`. `kind` is `PurseMove` and `may_take_held_back` is off except where E3 and F3 set them.

Selection takes only assets that the best block shows. A coin or an entry that is still being minted is never taken, so no transaction is built on an output that may never exist. An entry no readiness rule holds for yet is taken only with `may_take_held_back`.

One kind of input is not usable yet and is still taken: a coin inside a chain lock, because the lock ends at a known time. The operation registers it at once, which holds it (B1 invariant 2), and its transaction waits to be built until the lock has elapsed (B4 `Waiting`).

With `may_take_held_back`, every held-back input (B1 `HeldBack`) counts as usable now: an entry no readiness rule holds for yet, and a coin the recycling sweep would take. E3 and F3 set it only as the policy allows (A4). Entries that are usable without `may_take_held_back` are still taken before held-back entries, as the shipped wallet spends entries that are already private before those still gaining privacy. The strategies' own order applies within each of the two groups.

Selection has four strategies:
- **exact coins**: spend coins that already sum to the amount;
- **split**: reshape coins by splitting them (A5);
- **entries**: unload recycler entries, the largest first until they cover the amount, which costs one unload token per unload transaction (E1 invariant 4);
- **coins and entries**: spend every coin whole, since together they fall short of the amount, and unload entries for the rest as the entry strategy chooses them. The unload's surplus returns to the purse as change, so no more entries are unloaded, and no more tokens used, than the rest needs.

The order depends on the kind of the spend:

| Kind | Order |
|---|---|
| `User` | exact coins, split, coins and entries |
| `Product` | entries, exact coins, split, coins and entries |
| `PurseMove` | exact coins, split, entries, coins and entries |

So in a spend of the user, entries only ever cover what the coins do not, as in both shipped wallets, and a purse without coins pays from entries alone. Selection tries the strategies in this order, first over the inputs usable now and then over all inputs (invariant 5), and the first that succeeds is used. A strategy that needs entries succeeds only when the free tokens (D1 `count_tokens_for_new_operation`) reach the unload transactions that E1 would plan for them, or when nobody knows how many tokens are free (D1 invariant 1). So a product's payment whose entries need too many tokens is paid with coins when they cover it. When no strategy succeeds and one of them was short of tokens, selection fails with `NoUnloadToken`.

**Invariants**
1. **Selection reads a classification, never a policy.** Readiness is defined by B1 and computed at the time given to selection, so an entry's state already includes A4's thresholds. A chain lock is likewise already part of selectability. Selection applies no threshold of its own.
2. **The order of the strategies is fixed by who asked for the spend**, as in the shipped wallet (§5), and the policy does not set it (A4 invariant 2). A spend layer 2 makes for a product takes entries first, because spending an entry that is already private is better than creating one; every other spend takes coins first. A move between two purses has no counterpart in the shipped wallet. It mixes coins and entries only when neither covers the amount alone. After invariant 5's preference, this order is the sort key. Selection's own tie-breaks come after it and decide every remaining tie. Between two coins of one denomination it takes the older one, as both shipped wallets do, so that fewer coins reach the age cutoff. So two implementations with the same records and the same request choose the same records. This is required for conformance, not for performance.
3. Selection does **not** decide how to reshape coins. It establishes that the coins cover the amount, hands their exponents to A5, and applies A5's plan exactly as returned (A5, What it relies on). It chooses which individual coin of each exponent is consumed, using its own ordering.
4. **An amount above zero fails only for lack of value or of unload tokens.** It fails when the value it may take does not cover the request. Value that is still being minted does not count, so a payment can fail while the purse's own value is still settling, for example the change of a payment made a second before. Both shipped wallets do the same. It also fails when the request needs entries, alone or with every coin, and D1 counts too few tokens (D1 invariant 1). No request fails because of the denominations of its coins. Every operation accepts any coins that sum to its amount, and a split can always produce such coins from larger ones (A5's precondition).
5. **Usable now comes before usable later.** Among inputs that would cover the request, selection prefers those usable at once. This preference applies before the policy's spend order and before the tie-breaks of invariant 2. A payment waits only when nothing usable now covers it. With `may_take_held_back`, held-back inputs are usable now.

**Verified by** the determinism property, by exhaustively checking which purses fail over generated purses, and by checking a returned plan's outputs sum to the request.

---

#### B4 · Operation model

**Owns** each operation's identity and kind, the arguments it was started with, a requested cancellation, an export's release, the stored wait and end of an offload or a top-up (F3 invariant 4), and a top-up's deadline. Everything else about an operation is read from its transactions' records. **Band:** stateful, effect-free.

```rust
enum OpKind { Rebalance, Delete, TopUp, Offload, Export, Reclaim, Import, Reconstruct,
              Rescue, Recycle }
enum OperationEnd { Done, Failed, Cancelled }
enum StepWait { Until(Time), NextRun }                                         // NextRun: until the next run_due

fn begin(txn: StoreTxn, key: OpKey, kind: OpKind, arguments: Vec<u8>) -> Result<Started, Error>;
fn request_cancel(txn: StoreTxn, key: OpKey) -> Result<(), Error>;
fn cancel_requested(key: OpKey) -> bool;
fn record_release(txn: StoreTxn, export: OpKey);
fn record_end(txn: StoreTxn, key: OpKey, end: OperationEnd);
fn record_step_wait(txn: StoreTxn, key: OpKey, wait: StepWait);
fn step_wait(key: OpKey) -> Option<StepWait>;                                 // the stored wait of an operation that runs in steps
fn record_deadline(txn: StoreTxn, top_up: OpKey, deadline: Time);             // no step of the top-up starts after it
fn status(view: Snapshot, key: OpKey, now: Time) -> Result<StatusItem, Error>;
fn completion(view: Snapshot, key: OpKey) -> Option<Completion>;
fn open_operations(view: Snapshot) -> Vec<OpKey>;
```

- **`begin`** is the first step of every G1 primitive that starts an operation. `arguments` is the SCALE encoding of the primitive's arguments. If `key` is new, it records the operation and returns `New`. If `key` names an operation with the same kind and arguments, it returns `Joined` while that operation is open, and `Finished(completion)` once it has ended (invariant 5). If the kind or arguments differ, it fails with `KeyReused`.
- **`request_cancel`** records a cancellation request for an open operation (invariant 1). It fails with `NotCancellable` for an export and for the layer's own operations, and with `UnknownOperation` for an unknown key. A request for an operation that has already ended changes nothing and succeeds. **`cancel_requested`** is what C2's `prepare` reads.
- **`record_release`** records that an export was released (G1 `release_export`) or given up at start (G3 invariant 5); its status becomes `Failed(NotCommitted)`. **`record_step_wait`** stores the wait that F3 decides for an offload or a top-up, and the next step clears it; **`step_wait`** tells the caller that the operation is `Waiting`, and F2 when the host should call again at the latest. **`record_end`** stores the end of an offload or a top-up when F3 decides it. **`record_deadline`** stores the time after which a top-up starts no further step. The deadline is no argument of the operation, so a repeated call joins the top-up although it would end later.
- **`status`** computes the operation's current status and value progress from `view`: its records' statuses, C1's rows, B2's observation (for an import's observed outputs), the disclosure marks (for an export's commit) and B4's own stored facts, using the table and rules below. **`completion`** returns the completion once the status is terminal, and none before. **`open_operations`** lists operations whose status is not terminal; F2 resumes the layer's own from it.

**The caller chooses the identity.** An operation is named by a 32-byte identifier that the caller chooses and stores before calling. Operations are keyed by `(scope, id)`. The **scope** is an opaque value the caller supplies to keep its own callers apart (the layer above passes the product), and this layer gives it no meaning. The layer's own operations use the empty scope, which G1 refuses from a caller. Because a repeated call joins the existing operation instead of starting a second one, a caller can safely retry after it crashed between deciding to act and calling.

**An operation is a group of the durability layer's records**, registered under its identity. Its status is computed from the records' statuses, by the first row that applies:

| Records | Status |
|---|---|
| All stable, every one succeeded finally | `Done` |
| All stable, some succeeded finally | `PartiallyDone` |
| All stable, none succeeded | `Failed` |
| Some succeeded, on the best chain or finally | `Settling` |
| Some submitted | `Submitted` |
| Some waiting to be built, the inputs of one of them usable | `Preparing` |
| Otherwise: waiting to be built, no inputs yet usable (B3) | `Waiting` |

`Waiting` names no time. When a wait ends depends on rings, token periods and other operations, and the layer promises nothing about it. A load's input is its funding account's funds, which the status does not read, and C2 builds a load as soon as they cover it. So a load waiting to be built has no usable input, and a top-up waiting for its funds is `Waiting`. A record that failed while its rebuild policy allows another attempt is back to *waiting to be built*, so the operation returns to `Preparing` or `Waiting`.

For three kinds of operation, the status depends on more than the records.

An **import or reclaim** is judged per coin. It is `Done` when every coin moved (for a reclaim: moved, or was never minted), and `PartiallyDone` when some did. When none did, an import whose coins no best block showed before the deadline is `Failed(NothingArrived)`, and every other import or reclaim is `Failed(NothingMoved)`. A coin that an import skipped as unusable did not move (G1 `import`). A coin moved by an import settles at the exponent observed in its output account, and an import ends only once every moved coin's output has been observed and the ledger has the observed exponent, or the output account shows a coin of another instance (B1). A reclaim ends only once each coin has a result. Until then it is `Waiting`, or `Submitted` while the minting it waits for has an attempt in flight.

An operation with **no transaction of its own**, such as an export of coins that already have the right denominations, or a reconstruction, is `Preparing` until its own step is done, and then `Done`. An export's own step is its commit, and a released export is `Failed(NotCommitted)`. An export that also mints coins counts the coins it hands out unchanged as settled at its commit, so a minting that fails after the commit ends the export `PartiallyDone`.

An **offload** is `Waiting` between its steps (F3) until its stored end decides its terminal status, by the value paid out. Its progress counts only the value paid out.

A **top-up** is `Waiting` between its steps (F3) in the same way. Its stored end decides its terminal status, by the value loaded, so it is not over while another step can still load the rest.

**Identity never expires.** Records are never deleted (C1 invariant 1), so an operation's outcome stays readable for as long as the store exists. The outcome consists of its terminal status, its amount, and, for every transaction that succeeded, its hash, its finalized block, and the coin accounts it consumed and created. This outcome is the operation's **completion** (G1 `Completion`). A caller needs it to point at the payment on chain later (RFC-17's clearing reference). The completion is as sensitive as C1's rows (C1 invariant 6), and the layer above decides what of it reaches a product. A completion never names a recycler entry, because naming which entry an unload consumed would reveal the link that the ring hides (P7). For the same reason, an offload's completion lists only the transactions that pay out: its recycling transactions would link the coins it recycled to the destination of the value.

**Invariants**
1. **Cancellation is a request**, accepted until the operation ends. There are two exceptions. An export is ended by `release_export` before its commit and by `reclaim` after it. And the operations the layer starts itself under its reserved scope cannot be cancelled by any caller (`NotCancellable`). After a cancellation, `prepare` gives up every record of the operation at its next build (C2 invariant 5), and an attempt already in flight ends on its own status (E3 invariant 3). So a cancelled operation ends `Failed(Cancelled)`, or `PartiallyDone` if a transaction it had already submitted succeeds.
2. `Settling` is **provisional and never final**. It may be used for display.
3. `Done` means every transaction succeeded finally. `PartiallyDone` means some did and the rest failed. Partial success is a normal outcome, not an error. **`PartiallyDone(amount)`** is a status, not only a detail of the receipt. Its amount is read back from the records rather than accumulated in memory, so a caller that reconnects does not have to work out how far the operation got.
4. A receipt records only outcomes that reached a **stable** verdict, and its block references are always finalized ones.
5. **Calling again with the pair of a completed operation returns its completion. It never starts a second operation**, however late the call is. A caller that crashed while its payment was settling finds the operation and joins it, instead of starting it again and paying twice.
6. **Every status carries the operation's value progress**: the value already settled on a stable verdict, the value still in flight, and, of the value in flight, the part whose transaction succeeded on the best chain but not yet finally, all read back from the records. An operation of many transactions settles in steps. A caller that reports progress, as RFC-17's `Clearing { clearing, cleared }` does, needs the first two numbers at every step, not only at the end. An import counts a coin as in flight only once a block has shown it. A caller that reports a provisional outcome, as RFC-6's `Claimed { finalized: false }` does, needs the third: one transaction that succeeded on the best chain does not mean the whole amount did (invariant 2).

**Verified by** checking every combination of record statuses against the derived status, that a repeated `begin` with the same arguments joins and with different arguments is refused, and that cancellation is accepted until the terminal status for every operation but an export and the layer's own.

---

### Band C — The durability boundary
*Where the coinage layer registers its transactions with the durability layer, and what it supplies for the durability layer to call back.*

---

#### C1 · Registration

**Owns** the rows that tie each of the durability layer's records to this layer's assets: the inputs the record's transaction consumes, the outputs it creates, and the operation it belongs to. The unload token an attempt presents is in the record's policy parameters instead (E3), because each build picks its own. **Band:** stateful, effect-free.

These rows are the only place where an asset's use is recorded: B1 computes *in use* and *spent* from these rows and from the record's status. E3 writes them in the registration callback of the durability layer's registration (§1), and C1 checks them there.

```rust
type InstallationId = [u8; 32];     // A2
type RecordId       = i64;          // the durability layer's DurableTxId, which it assigns when it inserts the record (§1)

enum Asset {                        // what a row names: an index, never an account (invariant 6)
    Coin  { purse: PurseId, installation: InstallationId, index: u32 },
    Entry { purse: PurseId, installation: InstallationId, index: u32 },
    PeerCoin(AccountId),            // a coin a peer sent; only ever an input
}

struct RecordAssets {               // the rows of one record
    inputs: Vec<Asset>,
    outputs: Vec<Asset>,            // never a PeerCoin
}
enum Admission { Ordinary, Reclaim }   // whether a disclosed input may be taken (invariant 4)

enum RegisterError {
    InputTaken(Asset),              // invariant 2
    OutputNotFresh(Asset),          // invariant 3
    Disclosed(Asset),               // invariant 4
    Db(DbError),                    // the store failed
}

fn register(txn: StoreTxn, op: OpKey, admission: Admission,
            records: Vec<(RecordId, RecordAssets)>) -> Result<(), RegisterError>;
fn rows(record: RecordId) -> RecordAssets;
fn operation(record: RecordId) -> OpKey;
fn consumers(asset: Asset) -> Vec<RecordId>;     // every record that has the asset as an input
fn creator(asset: Asset) -> Option<RecordId>;    // the one record that creates it (invariant 3)
```

- **`register`** runs in the registration callback (§1), inside the durability layer's registration transaction `txn`, after the durability layer has inserted the records; `records` pairs each record's identity with its rows, in the order E3 planned them. It checks every row of every record against the rows already stored and against B2's disclosure marks, in the same store transaction. If every check passes, it writes all the rows. If any check fails, it writes nothing and returns the first failure; the durability layer then rolls back the whole registration, records included (invariant 1). For `Admission::Reclaim`, a disclosed input is accepted as invariant 4 describes. A reclaim's destination purse must be open, which G1 checks before registration (G1 invariant 4).
- **`rows`**, **`operation`**, **`consumers`** and **`creator`** read committed rows. B1 uses `consumers` and `creator` to classify an asset, C2 and E2 use `rows` to judge and build a record, and C2's oracle uses `creator` to find the transaction that mints an input.

**Invariants**
1. **Rows and record commit together.** A record without its rows would be a transaction whose effects nothing local expects. Rows without a record would hold assets for no transaction. So registration writes both or neither. Neither is ever deleted, not even after the asset is spent, because whether the asset is spent is read from them. B2's marks and counters are likewise append-only (B2 invariant 4).
2. **An asset is an input of at most one transaction that has not failed.** This is the layer's mutual exclusion. It is checked at registration, in the same store transaction, so two operations cannot claim the same coin or entry, even across a restart. An unload token is not an input, because no token is fixed at registration. C2's `prepare` (D1 `free_tokens`) keeps two records from presenting the same one.
3. **Every output is fresh**, and names exactly one transaction that creates it. An output that is already recorded is refused, and so is a key that a peer sent. Because outputs are fresh, an output that later exists on chain can be attributed to exactly one transaction, and that is what allows completion to be judged from chain state.
4. An asset whose secret may have been disclosed carries a **disclosure mark** (B2 invariant 2), and is never registered as an ordinary input again. Whoever holds the secret controls the asset, so the layer must stop treating the value as its own. A **reclaim** is the only exception. It moves a marked coin that is still in its account into a fresh account in the purse the caller names, and that purse must be open. An **import** of a coin this layer exported, which is a payment between two callers of one user agent, needs no exception: it names the coin as a `PeerCoin`, like any payee would, and only our own `Coin` carries the mark. Whichever side moves the coin first owns it.
5. **A spend records no dependency on the transaction that creates its input.** It waits for the coin itself, and ends at its deadline when the coin does not come, as in both shipped wallets (C2 invariant 5). Whoever needs the minting transaction finds it through the coin's own row (`creator`).
6. The rows store **purse-scoped indices, never account identifiers or member keys**. The exception is a coin a peer sent, which has no index here. Identities can be derived from indices, so the rows do not spell out which inputs produced which outputs. That link between inputs and outputs is what the recycler's anonymity set is meant to hide. But the durability layer keeps each attempt's hash next to the rows, and the hash leads to the transaction on chain and the accounts it names. So the store's encryption at rest (store contract, item 5) is what protects the link. The rows are therefore more sensitive than the asset records alone.

**Verified by** attempting every registration the invariants forbid and checking each is refused with nothing written, and by interrupting registration and checking that either everything or nothing was committed.

---

#### C2 · Durability plug-ins

**Owns** nothing; it is what the durability layer calls into. **Band:** pure decision with an effectful half.

C2 defines the layer's domain, `coinage` (§1), and is its completion oracle and its rebuild policy. The core adds the domain to the durability layer's list through `with_coinage` before it creates the durability layer, which is before this layer starts (§1). The durability layer calls the plug-ins; nothing in the coinage layer does.

**Domain definition.**

```rust
struct SharedLayerState;      // what G1 and G3 hold in memory, shared with the plug-ins (below)

struct CoinageChainReader {   // the People chain, which runs both pallets, as every component reads it
    coinage: Chain,           // reads of the coinage pallet, and the heads
    members: Members,         // reads of the members pallet, which holds the recycler rings (§1 `membership`)
    genesis: [u8; 32],
    instance: u32,            // the coinage instance the layer serves (A3)
}

struct CoinageDeps {
    store: Store,             // the shared store (§1)
    seed: Seed,               // derives every key the plug-ins sign with (A2)
    clock: Clock,
    chain: CoinageChainReader,
    stack_run: StackRun,      // the run of the stack that the People chain belongs to (B2 invariant 6)
    extrinsics: Extrinsics,   // the core's extrinsic builder, which E2 signs through
    personhood: Personhood,   // the person whose free tokens pay for unloads (D1)
    quota_tracker: UnloadQuotaTracker,     // D1; the running layer uses the same one
    layer_state: SharedLayerState,
    registry_contract: Option<[u8; 20]>,   // the registry contract the installation must be listed in; none when the stack names none
    spawner: Spawner,         // runs the builds of a batch side by side
}

fn with_coinage(list: DurableRegistry, deps: CoinageDeps) -> DurableRegistry;
```

- **`with_coinage`** returns `list` with the domain `coinage` added, on the People chain, with the completion oracle and the rebuild policy below. The name is a constant of C2 and never changes (§1).
- **`SharedLayerState`** is the one piece of in-memory state the plug-ins share with the layer. The core creates it closed and gives the same handle to `with_coinage` and to G3's `start`. G3 opens it at the end of its start sequence (G3 invariant 5). Once open, it gives G3's two reads of the chain parameters, and the `TopUpSigner` capability of each top-up that has not ended (G1 invariant 6). A plug-in never waits for a read: while the runtime has not been checked in this run, `prepare` answers no record (invariant 5). G1 and G3 write it; the plug-ins only read it. While it is closed, `prepare` answers no record (invariant 6).

`CoinageDeps` holds only what exists before this layer starts. It holds no `ChainParams`, because G3 reads them after the layer has started; everything in C2 that needs them is in `prepare`, behind the gate.

**The plug-ins.**

```rust
enum HeadKind { Finalized, Best }                            // which of a pass's two heads a question is about
enum AttemptFailure { Expired, DispatchFailed, Rejected }    // a failure about to be recorded (§1)

struct Window { birth: u32, period: u32 }    // valid from block `birth` up to, but not including, block `birth + period` (§1)
struct Submitted { record: RecordId, window: Window, params: Vec<u8> }   // a record with an attempt; params: its policy parameters (E3)
struct Waiting { record: RecordId, params: Vec<u8> }                     // a record waiting to be built

enum Build {
    Ready { bytes: Vec<u8>, birth: HashAndNumber, period: u32,     // the window encoded in the bytes (E2 invariant 3)
            params: Vec<u8> },                                // the parameters with the token this build picked (E3)
    Wait { tag: Vec<u8> },                                    // asked again at once when the layer fires the tag (§1)
    GiveUp,                                                   // fails the record (invariant 5)
}

// the completion oracle
fn open_pass(records: Vec<Submitted>, finalized: HashAndNumber, best: HashAndNumber) -> Option<Pass>;   // None: the snapshot could not be read
fn proven_completed(pass: &Pass, record: RecordId, head: HeadKind) -> bool;
fn proven_not_completed(pass: &Pass, record: RecordId, head: HeadKind) -> bool;
// the rebuild policy
fn can_retry(record: Submitted, failure: AttemptFailure) -> bool;
fn prepare(batch: Vec<Waiting>) -> Vec<(RecordId, Build)>;   // a record without an answer keeps waiting (invariant 5)
```

- **`open_pass`** is called once per recovery pass for a domain, with the domain's submitted records that the durability layer is deciding in that pass, and the pass's finalized and best heads (§1). It makes every read the answers need, at both heads, and returns a `Pass` that holds the results. It returns none only when it cannot read the snapshot; a chain read that fails gives an unknown result, not a failed pass (invariant 2).
- **`proven_completed`** and **`proven_not_completed`** answer from what `open_pass` read, without reading anything more. Their rules are below.
- **`can_retry`** answers from the failure, the record's retry policy (E3) and the clock alone (invariant 3).
- **`prepare`** returns, for each record of the batch it can decide, either the next attempt's bytes with the birth block and period encoded in them, or `GiveUp`. A record it does not answer, or answers with `Wait`, keeps waiting (invariant 5). It rebuilds the planned transaction from C1's rows and the call in the record's policy parameters, and builds it through E2: it reads the rings and the nonce at the best block, chooses the window, and assembles. For the claim of a coin that nobody had seen when it was registered, it first stores the exponent of the output, which is that of the coin (invariant 4). For an unload it first picks a token. It reads the quota at the best block of the round (D1 `read_for_build`) and takes the next of `free_tokens` for the records of the batch one after the other. Only if it took one, it reads the personhood ring that holds the user at the same block, because the proofs need its keys. Then it passes the quota and the picks to the tracker, and returns each token in the record's parameters. Both reads together end after 30 seconds at the latest, because the other records of the batch wait for them. The durability layer stores the parameters in the same write as the attempt. It then builds the records of the batch side by side, because a proof takes long. The period is A3's validity window. A coin or an entry that is there gets the full window, also when it is built close to the deadline or after it. A top-up's load has no input, so its window is halved until it ends before the deadline. The birth block is the latest finalized block, because a reorganisation could drop a later one and with it the transaction's validity. The proofs of an unload cover the birth block and the period, so both are chosen before the proofs are made. Each build chooses its own right before that, so it loses no time to the other builds of its round. The durability layer gets the bytes of a round together, so `prepare` starts no build once the round has built for 30 seconds. The records it leaves out are asked again in the next round.

The effectful half of each plug-in is its reads: `open_pass` reads one snapshot and the chain at the pass's two heads; `prepare` reads one snapshot, the clock, the `ChainParams` and a top-up's `TopUpSigner` capability through `SharedLayerState`, and at the best block its time, the inputs of an unload and, past a deadline, those of every record (invariant 5), the unload quota with the person's ring, the balance and the nonce of a funding account, and the rings of the entries. Each answer is a pure function of what was read. `can_retry` reads only the clock (invariant 3). The plug-ins read the clock themselves, because deadlines, margins and periods need it.

**The `coinage` oracle.** For each record, `open_pass` reads from one snapshot (B2 invariant 3) the record's rows (C1), the disclosure marks on its inputs and outputs (B2), every record that has one of its outputs as an input (C1 `consumers`), the record that creates each of its inputs (C1 `creator`), and the statuses of all of these (§1). From the chain, at each head, it reads: for each coin among the inputs and outputs, the coin at its account and, for an input, the lock on that account; for each entry, its ring membership and its position in its recycler collection and, for an input in a ring at that head, the state of its alias in that ring. Each chain read says that the asset is *present*, *absent*, or *unknown*, or that there is *another one*: a coin or an entry of another value or of another coinage instance under the same key. Somebody else may have put it there, or the claim moved it there after the payer had exchanged the coin (B1). Nobody can tell which, so it proves nothing about the record. It is no evidence that an output was created, nor that an input was spent.

These terms apply to one record at one head:
- An entry's alias is **not unloaded** when the entry is onboarding, because an unload proves membership of a ring and an onboarding entry was never in one, or when the entry is in a ring and its alias state there is read and is not unloaded. For a suspended entry, which holds no ring index to read the alias under, and for any read that failed, it is unknown.
- An input is **available** when it is a coin present at its account, or an entry whose membership is present and whose alias is not unloaded. A coin a peer sent and an input with a disclosure mark are never available, because someone else holds their key and could have spent them and sent another coin to the same account.
- An output is **untouched** when it has no disclosure mark and no record that has not failed has it as an input, records waiting to be built included.
- An input is **settled** when it is a coin this layer minted (C1 `creator`), with no disclosure mark, and the record that minted it has succeeded finally and its window is closed at the finalized head.
- **No failed dispatch shows** when no input coin is locked. A failed dispatch leaves the coin that the record wanted to spend, so the lock of another one at that account does not count, and neither does a lock that has ended. A coin that could not be read may be locked. An unpaid signed load needs no check, because its dispatch cannot fail in a valid block (§1). A failed dispatch of an unload does not show on its entries, so the layer cannot tell it from an unload that never reached a block (invariant 2).
- An entry among the outputs was **never loaded** when it is absent and less than one ring lifetime (A3) has passed since the birth block of the record. No ring that the record loaded an entry into can have been cleaned up by then.

`proven_completed` holds when any of these holds at the head:
1. an output of the record is present (only this record creates it, C1 invariant 3);
2. an entry input has its alias unloaded (only a successful unload does that, §1);
3. the record has at least one input, every input is settled, and every input is absent;
4. a record that has one of its outputs as an input has succeeded finally.

`proven_not_completed` holds when no failed dispatch shows at the head, and any of these holds there:
1. an input of the record is available;
2. an untouched output of the record is a coin that is absent, or an entry that was never loaded;
3. the transaction that creates one of its inputs has failed.

Each of the three rests on a fact that cannot reverse. A spent input never returns, because no key is used twice (P5) and nobody else holds the key. An untouched output can be created only by this record, and nothing could have spent it. A failed record created nothing (§1), so an input it would have minted never exists. While a coin is locked, the oracle leaves the answer to the search over blocks, which can still find the failed dispatch. The lock ends, so this holds the answer back only for a time.

What proves the result of a sent transaction once its window has closed, all at the finalized block:

| Kind | It took effect | It did not take effect |
|---|---|---|
| A spend of an own coin: split, transfer or recycling | An output is present, or the coin is absent and its minting is settled | The coin is present and not locked, an untouched output is an absent coin or an entry that was never loaded, or the minting failed |
| A claim of a peer's coin, or a reclaim | The new coin is present, or a later spend of it succeeded | The new coin is absent and untouched, or the minting of the reclaimed coin failed |
| An unload, also a rescue | An alias is unloaded, or an output is present | An entry is still in its ring or onboarding and its alias is not unloaded, or an untouched output is an absent coin or an entry that was never loaded |
| A top-up's load | The entry is present | The entry was never loaded |

Two cases are left to the search over blocks, and stay open when no node has the blocks any more. A payment from a coin whose minting the store does not know, because it was recovered or imported, can lose its coin and its outputs before the layer sees them, when the payee takes them at once. An application that stays closed for a whole ring lifetime can miss the result of an unload into the external asset or of a load. In both cases the inputs are gone from the chain, so the open record holds nothing the user could still spend. An open load still holds back later top-ups from the same account until they reach their deadline.

**The registry's domain is not C2's.** The core's `installation_registry` module supplies the oracle and the rebuild policy of `installation-registry` (F4 invariant 4). C2 only reads its result: `prepare` asks the module's stored record whether the current installation is registered in `contract` (invariant 5).

```
waiting to be built ──prepare: bytes──▶ submitted ──▶ succeeded on best chain ──▶ succeeded finally
        ▲                                   │                    │
        │ can_retry: yes                    ▼                    ▼ (withdrawn on reorganisation)
        └───────────────────────────── attempt failed         submitted
                                            │ can_retry: no, or prepare: give up
                                            ▼
                                          failed
```

**Invariants**
1. **What the best block shows is enough to act on, and never enough to conclude.** Reads for balances, for selection and for building use the best block, and so does the decision to stop waiting (invariant 5). These stay with the finalized chain: the birth block of a transaction, the verdict on a submitted transaction, the final claim of an exported coin, and the scan of a reconstruction. Building on an input that a reorganisation then drops is safe, because the transaction names that input: on a chain without it, the transaction cannot take effect either. It expires, and the record waits again. The oracle never uses a provisional status as evidence: rule 4 of `proven_completed` and rule 3 of `proven_not_completed` read only stable ones.
2. **The oracle claims only what the evidence proves.** Every rule needs each read it uses to be present or absent; an unknown read makes the rule not hold, so a failed read never becomes evidence. *Not completed* rests only on facts that cannot reverse (above). The oracle draws nothing from the absence of an alias state, because ring cleanup removes it (§1), and it takes an absent entry as never loaded only within one ring lifetime. For an unload, *not completed* does not say why. The entry is unspent either way, so the durability layer records an expiry also when the dispatch failed and nothing followed the attempt to its block. That is not only so while the app is closed. The watch of an attempt also ends after 30 seconds without an event, for example when finality is slow, and then the oracle answers before the search over blocks. Both shipped wallets do the same. It costs one more try, with another token, for each failure that nobody saw.
3. **`can_retry` reads no chain and no store.** The durability layer asks it just before it records a failure, and it answers at once from the failure, from the retry policy the record carries (E3) and from the clock. A failure that would happen again on the same inputs is not retried without limit, because nothing else would stop the loop: under `Until`, `Expired` is retried at any time and every other failure only until the deadline, as the shipped wallet does. This includes an unload whose dispatch failed. That attempt reached the chain and spent its token, and the next build picks another one, without a limit on the number of tries before the deadline (P10). Each rebuild is logged with the number of attempts that failed. A rescue is the exception. Its retry policy is `UntilDispatched` (E3), and `DispatchFailed` ends it. Its deadline is the ring's expiry, a week away, so repeated tries could use every free token until then, and F2 starts one new rescue in the next token period instead. `Rejected` means that no attempt reached the chain, and so does `Expired`, except for the failed unload of invariant 2: the durability layer records *expired* from a search of every finalized block of the window, from the oracle's *not completed*, or when the chain refuses bytes whose window has already closed. A cancellation is handled by `prepare`, which gives the record up at its next build, or at the end of the build that runs (invariant 5). For a record whose policy parameters do not decode, it answers *no* (E3).
4. **Both plug-ins never re-enter the layer, and write one fact only.** They never submit and never call back into the layer. The one thing `prepare` writes is the missing exponent of an import's output (B2 `set_missing_exponent`), before it builds the claim. They read one committed snapshot per call (B2 invariant 3).
5. **`prepare` builds exactly what was registered.** Every attempt of one transaction consumes the same inputs and creates the same outputs. An attempt that would change either is a different transaction and needs its own registration. Between two attempts only the unload token differs, and the start of the five minutes that a reclaim stores (E3). `prepare` decides whether to build a record from the record itself, the store and the chain, never from which other records the batch holds, because the batch need not hold every record that is waiting (§1). The one thing it takes from the batch is which tokens it has already picked. It may also wait for an earlier-registered transaction of the same signing account to reach a stable status, because the layer builds at most one transaction per signing account at a time, in registration order (E2 invariant 4).

   **A record keeps waiting** in these cases. Not answering is not a verdict: the record stays *waiting to be built*.
   - One of its inputs is not usable yet. The record names that input as its wait tag, and F1 fires the tag once a block shows the input usable.
   - It mints an export that is not yet committed, so no minting is built before its handoff is committed (G1 invariant 3). The record names the export as its wait tag, and `commit_export` fires it, so the build starts at the commit.
   - It is an unload, no token is free, and its deadline has not passed. The start counted the tokens (D1 invariant 1), so only a rebuild can find none. While the tokens cannot be read, it waits also after the deadline.
   - It is a top-up's load, and the funding account cannot cover it yet, or nobody has supplied the capability to sign for that account since the last restart (G1 invariant 6).
   - The current runtime was not checked in this run, or it fails A3's check (G3 invariant 7).
   - A registry is configured and the current installation's registration has not succeeded finally (G3 invariant 4).
   - The best block of the node is below the highest finalized block that F1 has seen (B2 invariant 6), so the node is behind. `prepare` then decides nothing.

   **`prepare` gives a record up** in these cases:
   - Its policy parameters do not decode (E3).
   - One of its inputs did not come, by the rule below.
   - It is an unload, its deadline has passed, and the best block shows that no token is free, or no ring holds the person. Tokens come back with the next period, but by then its caller has written it off, and a merchant would be paid twice.
   - It claims a peer's coin that turned out to belong to another coinage instance. It ends at once, because that coin never becomes one of this layer's.
   - It is a top-up's load past the operation's deadline, whatever its funding account holds, so the account is not charged for a top-up its caller has written off. A round can take long, so the deadline is looked at once more when the build of the load starts.
   - Its operation's cancellation was requested (B4 invariant 1). `prepare` looks again after the builds of a round, because a proof takes long.
   - It mints an export that was released, or that was not committed before a restart (G3 invariant 5).
   - It needs a funding signature, and the signer declines (G1 invariant 6).
   - Its call does not fit its inputs and outputs, for example a change that is worth more than the unloaded entries. That is an error of the planning, which no later build can correct.
   - It claims a peer's coin whose secret the store no longer holds.
   - It is an ordinary unload that waits to be built, and the ring of one of its entries comes within the rescue margin (F2 invariant 1). Giving up frees the entry for the rescue sweep. An attempt that is already submitted is not touched.

   **A reclaim is always a transaction.** It never cancels the minting of the coin it wants back, because the payee may already hold the coin's secret, and an input that a minting holds is never released early. A reclaim of a coin that is not minted yet waits for it and then moves it. Its deadline is five minutes. They start once the minting has succeeded finally, counted from its block or from the first best block that showed the coin, or at the reclaim if that is later. While the minting is open they do not run, so a coin that is minted late is not left to the payee. When the minting fails for good there is no coin, and the reclaim ends at once.

   **A record stops waiting when two things hold**: its operation's deadline has passed, and a read of the best block taken after the deadline shows an input absent. `prepare` makes that read itself, because the last observation B2 holds can be from before the application was closed. The deadline counts as passed only when both the clock of the device and the time of that block are past it. So neither a light client that starts at an old block nor a clock that jumps ahead ends a record too early. A coin is absent when its account holds none. An entry is absent when it is in no ring, onboarding, suspended or unloaded, or in another ring than the unload's first entry, because one unload proves all its entries in one ring. An input that is locked, or an entry that its ring's root does not include yet, is not absent. The rule is the same for the layer's own coins, a peer's coins and entries, and it is the rule of both shipped wallets.
   - Before the deadline a missing input only makes the record wait, because the input may land in the next block. The last observation is enough then. Only an unload also reads its entries at the best block before each build, because the chain checks an alias only at dispatch, where a failure still spends the free token.
   - After the deadline a present input is used, however late it is, so a coin that landed while the application was closed is still claimed.
   - A failed read does not show that an input is absent, so the record keeps waiting.
   - Every record that spends a coin or an entry has a deadline (E3), so none waits for ever.

   The rule needs no finalized block, because it ends only a record with no attempt in flight. Nothing of it can land afterwards, and its other inputs are free again. A submitted attempt is different. Only a finalized block, or the oracle's proof at the finalized head, decides it (§1).
6. **Building waits for the start sequence.** While `SharedLayerState` is closed, that is, until G3 has run its start sequence (G3 invariant 5), `prepare` answers no record. The durability layer can call the plug-ins from the moment the core creates it, which is before this layer has started (§1). Without the gate, an export that the last run left uncommitted could be minted before G3 gives it up. The oracle and `can_retry` need no gate: they build nothing and write nothing, and a disclosure mark that G3 has not yet deleted only removes evidence.

**Not here:** how a status is reached. Submission, following an attempt, recovery passes, reorganisation handling and the search over blocks belong to the durability layer. Also not handled: a coin-origin attempt whose dispatch failed and whose same bytes are included again after the coin's lock has expired, inside their window (§1). The durability layer records a failed dispatch read in a finalized block as final at once, so such a later success is not recorded (§5).

**Verified by** driving every status sequence, including a provisional success later withdrawn, against the oracle's answers at both heads; by checking each *not completed* rule against chains on which the transaction did complete and its outputs were spent afterwards, or its entries' ring was cleaned up; by checking that `prepare` never returns bytes whose inputs or outputs differ from the registration, nor a window different from the one encoded in the bytes; and by checking that `prepare` answers no record before G3's start sequence has run.

---

### Band D — Resources
*A pure decision over the unload-token supply.*

---

#### D1 · Unload-token supply

**Owns** the last answer of the chain about the user's free tokens, in memory. Everything else it computes from that answer, the records' policy parameters (E3) and their statuses. **Band:** pure, except the tracker below, which reads the chain.

Unloading a recycler entry costs one **unload token**. The layer uses only the free tokens of the user's personhood credential (§6). One key produces a fresh token identity per counter value, so a single key covers a whole period's allowance. Every wallet holds such a credential. A **period** is the chain's accounting window for the allowance, and a **slot** is one counter value within a period, that is, one token identity. The **allowance**, the free tokens of one period, is the chain's: its `get_free_unload_token_info` view function gives one for members of People and one for members of LitePeople, each the allowance at the current unload fee capped by the pallet, so it can change at any block.

**The source.** `ChainQuotaSource` is the only `UnloadQuotaSource`. It reads everything at one block, the best one of the moment or the one that a build names. It looks up the user's key in the People and the LitePeople collection, and takes the stronger one in which the root of the key's ring includes the key. At the same time it reads the allowances. Then it reads which slots of the period the chain lists as used. Reads that do not need each other's answers run side by side, because each step takes several requests to a node. When no such ring holds the user, that is the answer. When a read fails, or the keys are unavailable, the quota is not known.

**The tracker.** Neither the allowance nor the used tokens are observed at each block, and B2 stores neither. As in both shipped wallets, a tracker keeps the last answer of the chain for the user's collection in memory, the **quota**. It reads the chain when somebody asks and it has no quota of the current period. When that read fails, the quota is *not known*, and the next question reads again. That no personhood ring holds the user is a known answer: the user has no free token, so an operation that needs one is refused like any other with too few tokens. Each round of builds with an unload reads the tokens at its best block anyway and passes the result on. A token that another phone with the same seed used therefore counts as free until the next build or the next period, and an operation can start that then waits for a token.

The kept quota can also show too few tokens: after the user became a member of People, after the allowance rose, or when picked tokens expired unused. So before an operation is refused, or waits for the next period, because of too few tokens, the caller asks the tracker to read again and counts once more. When that read fails, the kept quota is still the answer, because it is the last one the chain gave for this period.

The read for a question ends after ten seconds at the latest, because a payment that would be refused waits for it. Only one question reads at a time. A caller who waited takes what was read meanwhile. When that read failed, the caller reads again. The kept quota can be looked at also while a read runs. A round of builds waits for no question. It has 30 seconds for its own read, because no unload can be built without the answer. When it records what it read during the read of a question, its quota stays, because it counts the picked tokens as used.

**The early read.** A payment that starts while the quota is not known is accepted. So that this is not so for the first payment of every day, `keep_quota_known` runs in the background as long as the layer does. It asks for the quota at the start and at the beginning of each period, and a minute after a read that failed. While no personhood ring holds the user, it looks again every hour, because a new user joins a ring some minutes after the first start. `run_due` does not read the quota, because it runs at each block (F2).

What this layer used since the last answer is known from its own records. The exception is an attempt that has ended: its record waits to be built again and no longer blocks the token, although the chain may have used it. So a build also passes on the tokens it picked, and the tracker counts them as used until the next read.

An unload that presents a token is **feeless**: it declares a fee ceiling of zero, and no account pays anything. So the layer holds no fee account, and nothing needs funding from outside.

```rust
struct TokenId { collection: PersonhoodCollection, period: u32, slot: u32 }   // one unload-token identity; collection: People or LitePeople
struct UnloadQuota {                 // the tokens of one period, as the chain last showed them
    period: u32,
    member_tokens: Option<MemberTokens>,   // none: no personhood ring holds the user, who then has no free token
}
struct MemberTokens { ring: PersonhoodRing, allowance: u32, used_slots: Set<u32> }
struct PersonhoodRing { collection: PersonhoodCollection, index: u32 }   // the ring in which the user proves to hold the tokens

trait UnloadQuotaSource {
    async fn read_quota(period: u32, block: Option<HashAndNumber>) -> Result<UnloadQuota, ReadFailed>;   // none: the best block
}
impl UnloadQuotaTracker {
    fn known_quota(now: Time, params: ChainParams) -> Option<UnloadQuota>;           // none: not known; never reads the chain
    async fn current_quota(now: Time, params: ChainParams) -> Option<UnloadQuota>;   // none: not known
    async fn read_again(outdated: UnloadQuota) -> UnloadQuota;                       // for a caller who found too few tokens in `outdated`
    async fn read_for_build(block: HashAndNumber, now: Time, params: ChainParams) -> Result<UnloadQuota, ReadFailed>;   // for a build that picks tokens
    fn record_build(quota: UnloadQuota, picked: Vec<TokenId>);   // what that build read and picked
}

async fn keep_quota_known(tracker: UnloadQuotaTracker, timer: Timer, now: fn() -> Time, params: fn() -> Option<ChainParams>);   // never returns

impl UnloadQuota {
    fn free_tokens(view: Snapshot) -> Iterator<TokenId>;          // the lowest slot first
    fn count_tokens_for_new_operation(view: Snapshot) -> usize;   // how many tokens a new operation can count on
    fn is_running_low(view: Snapshot, params: ChainParams) -> bool;
}
```

- **`known_quota`** returns the kept quota of the period that contains `now`, and never waits. **`current_quota`** returns the same, and reads the chain when none is kept. **`read_again`** reads the chain also when a quota is kept, unless a newer one than `outdated` is kept already. When the read fails, it returns `outdated`. **`read_for_build`** always reads the chain, and `prepare` waits with its unloads when that fails. **`record_build`** ignores a quota of an earlier period than the kept one. Everything that depends on the quota is a pure function that takes it as a parameter, so an operation asks before its store transaction begins.
- **`free_tokens`** returns the tokens of the quota that can still be spent, as defined below. The identity of a token names the collection too, so a token used as a member of LitePeople does not look free after the user becomes a member of People.
- **`count_tokens_for_new_operation`** is the number of free slots of the current period minus the number of unloads that are registered and not submitted, whatever period they were registered in. Each of those needs a token when it is built. It is what an operation is checked against before it starts (invariant 1).
- **`is_running_low`** holds when the number of free slots is at most the reserve (invariant 2). A quota that is not known is no evidence of an exhausted one, so B1 still counts the coins that are due as held back. The sweep waits until it is known (F2 invariant 6).

**The start counts tokens, and the build picks them.** E3 compares the tokens an operation needs with `count_tokens_for_new_operation` and refuses the operation when they are too few. When the quota is not known, for example after a restart without a connection, E3 starts the operation, because a thousand tokens may be free. Its build reads the tokens itself. It reserves no particular token. C2's `prepare` picks one of `free_tokens` each time it builds an unload, and the durability layer stores it with the attempt, so an attempt built again in a later period never presents a token of a period that has ended. B1's `coins_due_for_recycling` calls `is_running_low`. The balance does not depend on tokens: an entry that is ready counts as ready also when no token is left, as in both shipped wallets. G1 reports a short supply as `NoUnloadToken`.

**Invariants**
1. **An operation that is short of even one token is refused whole**, before anything is written. A partial start would spend its tokens and then fail anyway. This holds for every operation that unloads for a caller: a payment, an export to a merchant, an offload, and a payment a product asked for. A purse deletion that finds too few tokens registers nothing and stays open until a later `run_due` finds enough (G1 invariant 4). The tokens that waiting unloads need count as used. A build can still find no free token: another phone used them, the allowance fell, the quota was not known at the start, or the unload failed on chain and is built again. It then waits for the next period, or ends at its deadline.
2. **The reserve only stops the recycling the policy asks for.** Every operation may take any free slot. While `is_running_low` holds, B1's `coins_due_for_recycling` admits no coin, so the layer does not turn coins into entries that the remaining tokens may not be able to unload. Recycling a coin at the age cutoff is not stopped (F2 invariant 6). The reserve is the allowance times a per-network share (A3), rounded down: the shipped wallet's share is 20 percent, so an allowance below five has a reserve of zero. The reserve is outside the policy, so no setting changes it. No token is kept for the rescue sweep: it takes free slots like every other operation, and a rescue that finds none waits for the next period (P10).
3. **The pick is deterministic**: lowest free slot first, one record of the batch after the other, and no token twice. This is needed for conformance, because which token a payment spends is visible on chain. Without it, two implementations could satisfy every other invariant and still spend different tokens.

**A token is free** unless the chain showed it as used, or a record whose last attempt presents it may have used it. A record may have used its token while the attempt is submitted and has no outcome yet, and once the attempt has reached the chain, whether or not its dispatch succeeded. An attempt that ended without reaching the chain does not block its token. The chain's answer covers a token spent outside this store: before a wipe, or by another device on the same credential. **An unknown outcome blocks a token exactly as a use does**: spending a token that may already be used wastes the allowance and produces a transaction the runtime refuses.

**Verified by** enumerating supply against demand and checking that an operation either starts with every token it needs or not at all; by counting the reads of a scripted chain over questions, periods, failed reads and builds; and by checking that two unloads never present one token identity, within one batch and across a restart.

---

### Band E — Execution
*Effects only through the interfaces of §1.*

---

#### E1 · Transaction planning

**Owns** nothing. **Band:** pure. E1 is a function of a ledger snapshot.

E1 turns what an operation is asked to do into an ordered set of transactions: which call each transaction makes (§1), what it consumes, and what it creates and where. It plans every kind of operation.

```rust
enum Destination { Purse(PurseId), Export, External(AccountId) }   // Export: fresh accounts in the paying purse, whose secrets are handed out

enum PlanInput {
    Spend { selection: Selection, to: Destination },   // Selection: B3's result, or the inputs a sweep or an offload step chose (F2, F3)
    Import  { coins: Vec<PeerCoin>, into: PurseId },   // peer coins, each with its secret and the account the secret controls (C1 PeerCoin)
    Reclaim { coins: Vec<Asset>, into: PurseId },       // marked coins of this layer (C1 Admission::Reclaim)
    TopUp { from: AccountId, amount: Amount, into: PurseId },
    Recycle { coins: Vec<Asset>, into: PurseId },       // a recycling sweep (F2) or an offload's recycling step (F3)
}

enum Call { Split, Transfer, Recycle, UnloadToCoins, UnloadToExternal(AccountId),
            Load(AccountId) }    // §1's calls
struct PlannedOutput { kind: AssetKind, purse: PurseId, value: OutputValue }
enum OutputValue {
    Delivered(Exponent),            // a part of the value the operation delivers
    Change(Exponent),               // change for the paying purse
    ClaimedFromPeer(Option<Exponent>),   // an import's output, with the exponent of the coin it claims; none while no block has shown that coin (B1)
}

struct PlannedTransaction {
    call: Call,
    inputs: Vec<Asset>,
    outputs: Vec<PlannedOutput>,   // the caller binds each to a fresh index (E3)
}

struct Plan {
    transactions: Vec<PlannedTransaction>,
    coins_exported_as_is: Vec<Asset>,   // coins an export hands out with no transaction (G1 invariant 5)
}

fn plan(input: PlanInput, view: Snapshot, params: ChainParams) -> Plan;
fn tokens_needed(plan: Plan) -> usize;
```

- **`tokens_needed`** counts the unload transactions of a plan, which is the number of tokens the operation needs. An unload group that a cap splits counts once for each part (invariant 4).
- **`plan`** returns the transactions in a fixed order, each with its call, its inputs and the kind, purse and value of each output. A `Spend` produces the splits of the selection, transfers of coins already in shape, and one unload per unload group; for `Destination::Export`, a coin already in the right denomination is handed out as it is, with no transaction (G1 invariant 5), and every other coin is minted into a fresh account of the payer's own purse. An `Import` or a `Reclaim` produces one transfer per coin into a fresh account of `into`. For `Destination::Purse`, coins move by direct transfer, or by recycling into entries of the destination purse when A4's `move_through_recycler` is on. A `TopUp` produces the loads that turn `amount` from `from` into entries of `into`. A `Recycle` produces one recycle per coin, into fresh entries of `into`.

**Invariants**
1. **A payment's transactions are independent of one another.** Both split and unload name a destination for each coin they produce, so a payment's coins are minted directly where they end up: into fresh accounts of the payer's own, whose secrets are then exported. A payment never needs to mint a coin and then move it, and when one transaction fails, the others do not depend on it.
2. **No transaction depends on another one.** Selection takes only coins a best block shows (B3), so an operation never plans a spend of an output that is still being minted. The exception is a reclaim of a coin whose minting is open, and it waits for the coin, not for the transaction (C1 invariant 5). A5 guarantees that no split consumes another split's output, so a whole split plan is submitted in one round. And an offload plans each phase only from what a best block shows (F3 invariant 2).
3. Each unload group is one ring, and presents its own token. One unload names one ring at one revision, and all its proofs have to verify against that revision. The build reads the ring once, at the best block, and proves every entry of the group against what it read (E2). So the revisions at which the entries were last observed do not matter here, and grouping by them would only spend a second token. The group's outputs equal its inputs in value, and the group's own change takes the remainder. **No transaction mints into more than one purse**, except a move between purses, where the user chose to link the two purses (A4).
4. Per-transaction caps are chain limits, and they are enforced here, before anything is derived. An unload has two caps, on its entries and on its outputs. A group over either one is split across several transactions, each with its own token, so no transaction is built over a cap. How many outputs a group has depends on where its value divides into delivered value and change. So a group is planned first and cut in half until its outputs fit, as in the shipped iOS wallet. An unload to an external account creates outputs only for its change, because the chain pays the account one amount. The groups of the largest denomination deliver first, so the change comes out of the smallest one. Selection counts unloads with the same division, so it never promises fewer tokens than the plan needs.
5. **Planning is deterministic.** Outputs take the allocated indices in order, a group with too many entries is cut at a fixed size, and one with too many outputs in half. A plan names no unload token. The start only counts how many the plan needs, and each build picks its own (D1).

**Verified by** checking value conservation per group and cap compliance, and that no planned transaction consumes an output of the same plan.

---

#### E2 · Transaction assembly

**Owns** nothing. **Band:** pure, except for one read of the runtime at the birth block.

E2 turns one planned transaction into signed bytes: the call, the origin, the proofs, the validity window and the signature. Only C2's `prepare` calls it.

```rust
struct Transaction { call: Call, inputs: Vec<Asset>, outputs: Vec<(Asset, Exponent)> }   // C1's rows and the record's call

struct UnloadOrigin {            // what an unload presents besides its entries
    ring: RingSnapshot,          // the ring holding its entries; a type of the `membership` module (§1)
    exponent: Exponent,
    holder: TokenHolder,         // the person whose token pays, in the ring that holds them
    token: TokenId,
}

fn new(birth: HashAndNumber, period: u32, keys: AssetKeys, params: ChainParams) -> Assembler;   // one for each build
fn assemble_coin_spend(tx: Transaction, secret: CoinSecret) -> Vec<u8>;           // split, transfer, recycle
fn assemble_load(tx: Transaction, signer: TopUpSigner, nonce: u32) -> Option<Vec<u8>>;   // None: the signer declined
fn assemble_unload(tx: Transaction, origin: UnloadOrigin) -> Vec<u8>;
```

- **`new`** reads the runtime at the birth block once, gives every transaction the window from `birth` for `period` blocks, and holds the keys of the layer's own coins and entries (A2).
- **`assemble_coin_spend`**, **`assemble_load`** and **`assemble_unload`** build the bytes from their arguments alone, one for each kind of origin. The secret of a coin comes from the seed for the layer's own coins, or from an imported coin secret for a peer's coin (G1 invariant 5). The `TopUpSigner` capability signs a load (G1 invariant 6), and only it can decline.

C2's `prepare` reads what the bytes need and the layer cannot compute, at the best block: the ring, the person's ring and the nonce (invariant 4). The ring comes from the core's `membership` module, which reads its members and its revision from one block, so a proof never combines the members of one revision with the number of another.

**Invariants**
1. Each origin (§1) has exactly one construction path, so the rules specific to that origin are enforced in one place rather than at each use.
2. A transaction presents the token that `prepare` picked for this build (D1 `free_tokens`), and the durability layer stores that token with the attempt. Assembly takes nothing from a pool and writes nothing. Whether the token was spent is read from what happened to the attempts (D1).
3. **Every transaction is mortal**, and the validity window that the durability layer records is the window actually encoded in the bytes. Mortality is what bounds the durability layer's search, and what lets it eventually declare an unresolved transaction dead. An immortal transaction never reaches such a point, so its inputs could never safely be freed. If the recorded window differed from the encoded one, the durability layer would be answering a question about a different transaction.
4. Assembly takes as arguments what it cannot compute: the ring holding a key, the ring of the person, and the nonce of an account that signs. **The layer owns its nonces.** The nonce of a funding account is read at the best block, and `prepare` waits until the previous transaction of that account has a stable status (C2 invariant 5). A best block is never older than the finalized block that status rests on, so the nonce already counts that transaction. These values are read before the assembly starts, so the byte-building itself stays pure and can be tested with fixed vectors.

**Verified by** fixed vectors: a planned transaction plus a fixed context and window must produce fixed bytes.

---

#### E3 · Operation start

**Owns** nothing; it takes an operation from request to registration. **Band:** pure decision with an effectful half. The effectful half is the registration's store transaction; selection, the token count and planning are pure functions of the state read in that store transaction (B3, D1, E1).

Every primitive of G1 that starts transactions does so through E3, after B4 has given the operation its identity. Building attempts afterwards is C2's: the durability layer calls `prepare` and `can_retry`, and the layer itself never submits, tracks or retries.

```rust
struct StartedOperation { transactions: Vec<RecordId>, exported: Vec<ExportedCoin> }   // exported: for an export only

enum StartRequest {
    SelectInputs { from: PurseId, amount: Amount, to: SpendDestination,   // B3 chooses the inputs
                   kind: SpendKind, held_back_confirmed: bool },          // B3's SpendKind: PurseMove for a rebalance; held_back_confirmed: A4
    InputsChosen(PlanInput),                                             // the caller already chose: a sweep, an offload step, a claim, a top-up
}
enum SpendDestination { Purse(PurseId), Export }   // not External: such a spend takes only entries, which its caller chooses

async fn start_new_operation(op: Op, operation: NewOperation, request: StartRequest, tracker: UnloadQuotaTracker, now: Time, params: ChainParams) -> Result<StartOutcome, Error>;
async fn start_next_step(planned_on: OperationProgress, retry: Retry, request: StartRequest, tracker: UnloadQuotaTracker, now: Time, params: ChainParams) -> Result<StartedOperation, Error>;
fn needs_confirmation(facts: WalletFacts, request: StartRequest) -> bool;   // B1's WalletFacts
```

**`start_new_operation`** records the operation (B4 `begin`) in the same store transaction, and answers that it exists when the key names it already. **`start_next_step`** starts more transactions of an operation that is recorded. Both are called a start below, and run these steps:

```
1. Plan       the plan callback, inside the registration's store transaction (§1), reading through it:
              refuse with StepOutdated when something happened to the operation since the step
              was planned, and clear its stored wait (B4);
              for SelectInputs, B3 chooses the inputs; plan the transactions (E1 plan); refuse with
              NoUnloadToken when the quota is known and the plan needs more tokens
              (E1 tokens_needed) than D1 count_tokens_for_new_operation counts;
              allocate a fresh index for each planned output (B2 allocate);
              for an export, write the uncommitted disclosure marks (B2 mark_disclosed);
              for an import, keep the peer coins' secrets under this operation (B2 store_peer_secrets);
              return each planned transaction's call, retry policy and unpicked token as its policy parameters
2. Rows       the registration callback, in the same store transaction, with the records'
              identities in the order step 1 planned them: write C1's rows (C1 register);
              for an export, record its coins with the operation (B4)
                                                                → waiting to be built
```

**Steps of a recorded operation.** An offload, a top-up and a purse deletion decide a step from one read of the ledger and register it in a later store transaction. Two runs can overlap in between: the caller's first step and the one that a new block causes. C1 refuses the second registration only when both take the same input. A load has no input, and two plans of one offload can take different entries. So a step comes with the `OperationProgress` it was planned on: the key of the operation, how many records it had, whether it was cancelled and whether it had ended. Step 1 compares this with the store and refuses the step when anything has changed. F3 stores a wait and an end only under the same condition.

**Policy parameters.** Each record's policy parameters are the SCALE encoding of four values, in this order: a version number, currently 1, as one byte; the record's call, by name (G3 invariant 7); its retry policy (G1 `Retry`); and its unload token. The token is *not picked* at registration, *picked* with a `TokenId` once an attempt was built, and *unknown* for an unload that was imported (B2). The durability layer stores them with the record and hands them back to C2 in every later release, so a release that changes the layout adds a new version and keeps decoding every earlier one. For a record whose parameters do not decode, `prepare` gives the record up and `can_retry` answers no (C2 invariants 3 and 5).

The registration is made in the domain `coinage` (§1). Step 1 refuses a `TopUp` above a million dollars with `AmountTooLarge` before it plans it, because the number of transactions grows with the amount and a product chooses it. It also refuses a request with nothing to do, such as a spend of zero cents or an import of no coins, with `EmptyRequest`, because the durability layer would otherwise register an operation with no records. C1 `register` is called with `Admission::Reclaim` for `PlanInput::Reclaim`, and with `Admission::Ordinary` for everything else. For `SelectInputs`, C1 never refuses an input B3 chose, because selection reads the state the registration commits against (invariant 1). For `InputsChosen`, the caller chose the inputs from its own snapshot; if C1 refuses one because another registration took it first, the registration rolls back and the start fails with `InputTaken`, and the caller decides again from a fresh snapshot. Otherwise a start fails, with nothing written, only when selection fails (`InsufficientFunds`, B3 invariant 4), when the user has to confirm held-back value (`NeedsConfirmation`, below), when the tokens are short (`NoUnloadToken`, D1 invariant 1), or when something happened to the operation since the step was planned (`StepOutdated`). On success it returns the records, and for an export the coins and their secrets (invariant 4). Nothing is built at registration. The bytes are built later, when the inputs are usable and, for an export, once the handoff is committed.

**The unload quota (D1).** A start takes the quota that the tracker knows, and does not wait for the chain. An operation that waits is not stored, so the user would lose the payment by closing the app. While the quota is not known, the operation starts whatever it needs, and its build reads the tokens itself. The chain is read in two cases only, once each time, and the start then runs again with the answer. The first case is a known quota that is too small. Only a start that still finds too few tokens fails with `NoUnloadToken`. The second case is a spend that is not covered while the quota is not known. When few tokens are left, the recycling stops, and the coins that were due for it cover more.

**Held-back value (A4).** For `SelectInputs`, B3 selects with the request's `kind`, and first with `may_take_held_back` off. If that fails with `InsufficientFunds`, E3 reads the stored policy's setting for the kind: `held_back_for_user` for `User` and `held_back_for_products` for `Product`. A `PurseMove` never takes held-back value. E3 selects again with `may_take_held_back` on when the setting is `Always` or `AfterConfirmation`. It does this also while value is still being minted that would cover the amount, as both shipped wallets do. When that selection fails too, the start fails with its reason, also without a confirmation. So a payment that only held-back entries cover is refused with `NoUnloadToken` when no token is free. When the selection succeeds but the setting is `AfterConfirmation` and `held_back_confirmed` is not set, the start fails with `NeedsConfirmation`. **`needs_confirmation`** answers the same question before a start, for a caller that wants to ask the user first. It is only an early answer: another payment can take a coin between the two, and the start then answers `NeedsConfirmation` from the state it would change.

**The retry policy is an argument, not a global setting**, because the right policy depends on what the caller is doing, not on the user's privacy preference. It is G1's `Retry`, given in each operation's `Op`, and stored in each record's policy parameters, where C2's `can_retry` reads it:

| Instance | Behaviour | Why |
|---|---|---|
| Until a time | Rebuild while the inputs are on chain; past a time the caller sets, retry only an expiry, give up once an input is gone, and give a top-up's load up at once | An interactive send that the user expects to complete, or a claim due by a deadline whose coin may still arrive |
| Until dispatched | As *until a time*, and a failed dispatch ends it at once | A rescue. Its deadline is a week away, and each failed dispatch spends one free token |
| After the minting | As *until a time*, with a deadline five minutes after the coin's minting has succeeded finally (C2 invariant 5). `prepare` stores with each attempt when the minutes started, because `can_retry` reads no store | A reclaim, whose coin may still be being minted |
| None | Fail on the first unsuccessful verdict, or when an input is absent, or the payer of a load cannot pay, at the first look | A flow whose caller prefers a quick failure to a wait |

**Every transaction that spends a coin or an entry has a deadline**, so none holds its inputs without a limit. Where no caller sets one, the layer does: five minutes for a reclaim, and one token period for a move between purses, for each drain of a purse deletion and for each transaction of an offload.

Whether to retry past the deadline depends on **why** an attempt failed. An attempt that expired without being included may be rebuilt while its inputs are still on chain. An attempt whose dispatch failed, or which the runtime refused, can mean that the request itself is wrong, so it is rebuilt only until the deadline. For an unload, each such try spends one token (§1).

**Invariants**
1. **A selection is made on the state it commits against.** Selection runs in the plan callback, inside the registration's store transaction, and while that transaction is open no other write runs (§1). So no other registration can take a selected input before this one commits, and a selection that is rolled back holds nothing. C1 invariant 2 still checks every input in the same transaction. That check is what refuses an input that the caller of an `InputsChosen` start chose from an older snapshot, which would otherwise be spent twice.
2. **Registration comes before building, without exception.** No bytes are built for inputs that no registration holds, and every attempt the durability layer submits belongs to a record whose rows are already durable.
3. **Once an attempt is in flight, the layer can no longer stop it.** A cancellation still stops every rebuild after it, but the attempt already in flight is settled by the durability layer's status and never by a local decision.
4. **Exported coin secrets are released as soon as the registration is durable** (step 2), before any bytes are built. They are derived before the commit, so an export whose keys cannot be derived records nothing. So a payment can be sent without waiting for proving or finality. This is safe because a secret controls only its output account, and the registration fixes that account for every attempt (C2 invariant 5), so the payee's key works as soon as the coin lands. If the transaction never succeeds, the coin never exists, the inputs are free again (B1 invariant 2), and the index is never used again (B2 invariant 4). Every other consumer of an output waits until a best block shows it (B3).

**Verified by** driving every path against a model durability layer that calls `prepare` and `can_retry`; by interrupting at each step and checking that the store holds either the whole registration or none of it; and by checking every record status has a B4 status to project onto.

---

### Band F — Autonomy
*What the layer does when nobody asked.*

---

#### F1 · Observation

**Owns** nothing; it feeds B2. **Band:** effectful. It reads the chain, writes only B2's observation, and wakes waiting transactions of the durability layer.

F1 keeps B2's observation current. The core calls it whenever the People chain has a new best head (F2 invariant 2). The best block is the newest one, and a reorganisation can still replace it, so what F1 stored can be taken back by the next call. The layer accepts that, as both shipped wallets do. A coin counts and can be spent seconds after it landed, and a balance that a reorganisation changes is corrected at the next block. At each block it reads every piece of chain state that backs a record (coin storage and coin locks, ring membership and status, each ring's unloaded count, and the state of each alias), and hands the result to B2. Unload tokens are not observed (D1).

```rust
fn observe(now: Time) -> HashAndNumber;                         // one round at the best block of this moment
fn refresh_peer_coins(accounts: Vec<AccountId>, now: Time);     // one read of the coins that an import is about to claim
```

- **`observe`** chooses the best block itself, after it has read the ledger, and returns that block. The new head that caused the call is only a signal. It reads, at that block, the facts of the coins and entries B2 holds, and passes them to B2 `record_observations` as one `BlockReads` value, in one store transaction (B2). For an entry in a ring, the facts include the ring's unloaded count, none when the runtime keeps no such count. An item whose read failed is passed as `ReadFailed`, never as absent, so the last stored value stands (B2 invariant 6).
  - **What it skips.** It does not read an asset whose fate is settled: the output of a failed transaction, an asset whose consumer succeeded finally, an exported coin whose claim is final, and a peer's coin whose claim has ended. It keeps reading a coin or an entry that is *gone* or *unloaded elsewhere*, because a reorganisation can bring it back.
  - **Exported coins.** An exported coin that is absent at the best block, and whose claim is not final yet, is also read at the finalized block of the same moment. When that read makes the claim final by B1's rule, F1 records it (B2 `record_final_claims`). This read serves only the claim, never the end of a waiting transaction.
  - **Peer coins.** The coins that open claims take are read like any other coin. C2 stores the denomination of a claim's output when it builds the claim, and until then no round reads the output, because it cannot be on chain.
  - **Changed values.** Where the best block shows an own coin with another exponent than B2 holds, and the transaction that creates the coin has succeeded finally, the same store transaction corrects the exponent (B1). F1 compares at every round, because the success can be recorded after the block that showed the coin. Nothing is written when the values agree, and nothing when B2 refuses the reads because the node is behind (B2 invariant 6).
  - **After the store transaction**, F1 fires the wait tag of every input of a waiting transaction that the block shows usable, by the same judgement as C2, so a waiting claim is built at once (C2 invariant 5). It also fires the tag of a peer coin that turned out to belong to another coinage instance, so its claim ends at once. `observe` then returns the block. The layer, which called it, compares the runtime version at that block with the version of G3's latest check, and calls G3 `revalidate(block)` when they differ. Finally it publishes `Event::NewBlock(block)` through G2, on which the host's entry point is called (F2 invariant 2).
  - **How it reads.** Blocks come every two seconds, so a round must not take longer, whatever the wallet holds. Each kind of value is one read of many keys, across all denominations and rings: the coins, their locks, the positions of the entries' keys, the counts and the root of each ring, the states of the aliases, and the unloaded counts. Each ring is read once. Reads that do not need each other's answers run side by side. One request names at most 500 keys, and four requests of one read run at a time. F1 keeps the accounts, member keys and aliases that it has derived, which are public, so a later round derives only the keys of new assets.
- **`refresh_peer_coins`** reads the coins that an import is about to claim, once, at the best block, and stores what it shows. It does not wait for a running round (invariant 5). The import then knows the denomination of each coin that is there, and C2 can build the claims without waiting for the next block (G1 `import`). A failed read stores nothing and does not stop the import.
- **On a node that is behind**, that is, when the best block is below the highest finalized one that B2 has seen, a round changes no value. Its reads count as failed (B2 invariant 6), no claim becomes final, and no wait tag is fired.

**Invariants**
1. **Observation alone can never determine local state**, for two reasons. First, not all local state has a representation on chain: a coin handed to a peer out of band is in use for the coinage layer, while its account on chain is still empty. Second, an empty coin account is ambiguous: it means either "spent" or "not landed yet", and one read does not tell the two apart. B1 calls a coin *gone* only with two more facts: its minting has succeeded finally, and a best block has shown it before. The one other case is a coin of another instance at the account of a minting that succeeded.
2. Therefore **an empty account must not retire the record.** An empty account is evidence, not a conclusion. Only the durability layer may draw a conclusion from it, through C2's oracle and its own rules. So F1 is not a projection of chain state onto local state.
3. F1 answers *what the coinage layer owns and in what condition*, for the balance, for selection, and for the checks made before a transaction is built. It does **not** answer *whether a transaction of this layer happened*; only the durability layer answers that. Keeping the two questions apart prevents the coinage layer from reaching a conclusion that the durability layer would contradict.
4. **It stores facts, never a verdict.** A4's thresholds are applied when readiness is read (B1 invariant 3). F1 records the facts that readiness needs, such as a ring's member count and the instant an entry joined the ring.
5. Every `BlockReads` value F1 passes to B2 is read at one block, never assembled from reads at two block heights. The finalized reads of exported coins are a second set of facts. One round of reads runs at a time, so an older round never overwrites what a newer one stored. `refresh_peer_coins` may read beside it, because a user waits for the import. The two do not read the same coin, because a round reads a peer's coin only once a claim of it is registered, and an import reads its coins before that. Only a second import of a coin whose claim is still open can overlap with a round. The next round then corrects what the slower one stored. When a new best block arrives during a round, only the newest one is read next.
6. The layer does not poll the chain on its own. Callers read B2's observation, and the chain subscription keeps it current through `observe`. A deployment that cannot subscribe calls `observe` on a timer instead, but that is a degraded mode and must be stated as such, not treated as the design.

**Verified by** checking that no sequence of observations alone moves a record to a terminal state, and that a failed read never reaches B2 as absent.

---

#### F2 · Maintenance

**Owns** nothing; it schedules over B2's records. **Band:** pure decision with an effectful half. The effectful half reads one snapshot and plans everything on it, starts operations through E3, and deletes imported secrets in B2; what it starts is a pure function of that snapshot, `now` and the `ChainParams` G3 holds (invariant 3).

F2 is the behaviour of G1's entry point `run_due(now) -> MaintenanceReport`: it runs everything that is due at `now`, starts it as operations of the layer's own, and returns at once.

The chain limits both forms that value can take, coins and entries, in different ways. A coin that has moved too often can no longer be transferred or split (§1). An entry is archived when its ring reaches the end of its life, and that happens on the clock. After that no unload of this layer reaches its value (B1). Two sweeps move value between the two forms:

```
        ┌──────────── coin-age recycling ────────────┐
        │                                            ▼
      Coin                                        Entry
        ▲                                            │
        └────────── ring-expiration rescue ──────────┘
```

Both thresholds come from A4. When a coin is old enough to recycle is a privacy choice. How much value may sit in the recycler at once is part of the same trade between privacy and availability.

- **`run_due(now)`** starts, in this order and from the records alone (invariant 3):
  1. a **rescue** for every entry whose ring is within the rescue margin of its expiry (invariant 1): an operation of its own, under the layer's reserved scope, that unloads one unload group into fresh coins of the purse the entries belong to (E3 `start_new_operation` with `PlanInput::Spend`, `Destination::Purse`). E1's division into unload groups gives the groups, so a rescue never creates more coins than one unload may. It is recorded with its kind `Rescue` in B4, by which C2 tells it from the unloads that leave an expiring ring to it. It runs, with retry policy `UntilDispatched(the ring's expiry)`. A rescue that fails on chain ends (C2 invariant 3), and F2 starts no other one for the same entries in that token period. It knows the period from the token that the failed attempt presented. So a rescue that keeps failing uses one token a day. F2 starts only as many rescues as tokens are free, and the others wait for the next token period. While nobody knows how many are free, no rescue starts;
  2. a **recycling** for every coin at the age cutoff, and, while the number of free tokens is known, for every coin B1's `coins_due_for_recycling` returns (invariant 6): an operation of its own that recycles one coin into fresh entries of the purse it belongs to (E3 `start_new_operation` with `PlanInput::Recycle`), with retry policy `Until` one token period after it starts; a recycling that gives up leaves its coin to be recycled by a later call;
  3. the next **Plan** of every open offload that has no unload without a final result and does not wait for a later time (B4 `step_wait`, F3 invariant 2). Each offload is planned on its own, so one that waits for a token does not hold up a later one. Then the next **step** of every open top-up that has no load without a final result (F3);
  4. the **drain** of every purse with a deletion open: of what the purse holds and no drain of this run has taken yet (G1 invariant 4);
  5. the **first scans** while a known installation has not had one (F4 invariant 5), and the continuation of every reconstruction a restart interrupted, from its stored progress (F4);
  6. and, in one store transaction, it deletes the secret of every claim that has ended for good (B2 `delete_peer_secrets`). It starts from the stored secrets, so it writes nothing when there are none. It deletes only the entry of that claim, because a new claim of the same coin can be open. A crash before this only repeats it at the next call.

  A sweep's outputs land in the purse its input belongs to, under the current installation (B2 invariants 4 and 5). The layer's own operations take their ids from B2's counter.
- It returns a `MaintenanceReport`: `started` lists the operations it started, `purses_to_check_again` lists the purses for which it cannot tell what is due (invariant 5), and `call_again_within` is the time until the earliest instant at which something becomes due from the current records: an entry's ring reaching its rescue margin, the stored wait of an offload or a top-up ending, or the next token period when a rescue has failed or has no token. A coin's age changes only when the coin moves, so the clock alone never makes a coin due. It is none when no such instant exists, and zero when `purses_to_check_again` is not empty or the current runtime fails A3's check.

**Invariants**
1. **The rescue sweep prevents loss; the coin-age sweep keeps value spendable.** Ring expiry happens on the clock, so the rescue sweep protects value even when nobody uses the wallet. Without the rescue sweep, an idle user's entries would end in the chain's archive without any warning. This is the only way value gets out of reach of a wallet whose seed and chain identity are intact. The rescue sweep unloads an entry once its ring is within the **rescue margin** of its expiry; the rescue margin is a per-network duration (A3). A coin at the age cutoff can still be recycled, so the coin-age sweep does not prevent any loss. It recycles a coin no later than the cutoff, so that the coin's value comes back as entries in the background and does not stay unspendable.
2. **Scheduling is a host obligation.** The layer is given the current time (§1), but nothing wakes it up: it can say what is due now, but it cannot arrange to be called. So it provides an entry point that runs whatever is due at a given instant and reports how long the host may wait before calling again. If a host never calls the entry point, the wallet loses value once a ring expires.

   Three mechanisms invoke the layer, and each covers a case the others do not:
   - **While the layer is running and subscribed** (F1 invariant 6), each new block counts as a call: the core follows the chain's best heads, F1 observes each one and publishes `Event::NewBlock`, and the core calls the entry point (layer 2's `run_due`) on it, so a host in the foreground does not need to poll.
   - **While any transaction is open**, the durability layer keeps running in the background where the platform allows it (§1), so a registered payment or sweep completes even with the application closed.
   - **The host's periodic call** covers the remaining case: an idle wallet with no transaction in flight. That is exactly when a ring can expire without anyone noticing, so neither of the other two mechanisms can replace the periodic call.

   A platform with no background execution at all, such as a browser tab, has only the first mechanism, and a wallet there is safe only while it is open. A host on such a platform must tell the user so.
3. **Scheduling holds no persisted state.** The sweeps decide what to do from the records themselves (a coin's age, an entry's ring deadline, a stored wait), not from the time elapsed since the last call. So the entry point is safe to call at any frequency, and a restart loses nothing. What one call starts depends only on those facts: rescues ordered by ring deadline, then recycling ordered by coin age, with ties broken by purse, installation and index. Each rescue is a separate operation for one unload transaction, and each recycling is a separate operation for one coin, so a short supply of tokens delays only the rescues that the supply cannot cover (D1 invariant 1). A sweep that consumes an asset from another installation creates its outputs in the same purse, under the current installation. One call also runs Plan for every open offload whose current step and wait have ended (F3 invariant 4) and the next step of every open top-up, starts the first scans while one is missing (F4 invariant 5), and resumes every reconstruction that a restart interrupted. The layer's own operations take their ids from a counter in B2.
4. A call never waits. Anything that needs a second look, such as an entry whose ring has not yet filled, is reported and handled at the next call.
5. **An empty result is not evidence that observation ran**, and the sweep reports this explicitly instead of leaving it to the caller. An entry that nobody has observed has no recorded ring deadline, and a missing deadline looks the same as a ring that still accepts members. So the sweep reports **three** outcomes: work done (`started` is not empty), nothing due (both lists are empty), and *cannot tell* (`purses_to_check_again` is not empty). *Cannot tell* names the purses with an asset whose observation is missing or stale although a block can still change it (F1), or whose due rescue cannot start because nobody knows yet how many tokens are free or because the runtime fails a check (G3 invariant 1). One call can report work done and *cannot tell* together. If *cannot tell* were reported as *nothing due*, a wallet that never read the chain would report a clean sweep while its rings expire.
6. **The recycling sweep enforces A4's `max_unavailable_share`** through B1's `coins_due_for_recycling`, and it is the only component that does. The unavailable value counts every coin and entry still minting and every entry not yet selectable, so the outputs of the sweep's own recyclings still in progress use up headroom. A sweep that did not count them would use the same headroom again in every batch. A coin is admitted while any headroom is left, even if it overshoots the cap: a coin worth more than the whole headroom is recycled instead of waiting for the age cutoff, and the next coin finds no headroom. While D1's `is_running_low` holds, no coin is admitted (D1 invariant 2). While nobody knows how many tokens are free, the sweep takes none of these coins either, although B1 already counts them as held back. An entry cannot be spent without a token, and a user in no personhood ring has none. The rescue sweep is **exempt** from the cap: it moves value from entries back to coins, and an entry whose ring is expiring is not a privacy choice the user can decline. If the cap applied to the rescue sweep too, a privacy setting could stop the sweep that prevents loss. Recycling a coin at the age cutoff is exempt from the cap and from the reserve: the coin cannot be spent, and holding it back would only keep it unspendable longer, which A4's first outer limit forbids.

**Verified by** advancing a model clock past each deadline and checking that the sweep fires; by the negative case of invariant 5: when the deadline is *absent* rather than distant, advancing the clock by years changes nothing; and by checking that `call_again_within` never lies past the next instant at which a deadline is reached.

---

#### F3 · Offload and top-up steps

**Owns** nothing; it decides each step of an `offload` and of a `top_up` operation. **Band:** pure decision with an effectful half. The effectful half reads a snapshot and then starts a step through E3 or stores a wait or an end in B4; the choice of step is a pure function of the snapshot, the remaining amount and `now`.

F3 is the behaviour of G1's `offload(op, from, amount, to, initiator, confirmed)`: it moves `amount` out of the purse `from` into the external asset's account `to`. Offload and top-up are the only operations that are planned in more than one step. Each step registers its transactions under the offload's own operation key through E3 `start_next_step`, and B4 stores the offload's wait and its end.

```
        ┌───────────────────────────────────────────────┐
        ▼                                               │
      Plan ──entries cover the amount──▶ Pay out ───▶ Done
        │                                               ▲
        ├──coins cover the deficit──▶ Recycle ──────────┘
        ├──an unload is open──▶ AwaitResult ─────────────┐
        ├──entries still waiting──▶ Wait(ready_at) ──────┤
        ├──no unload token is free──▶ Wait(next period) ─┤
        ├──only transient holders cover it──▶ Wait(short)┤
        └──nothing covers it──▶ Failed                   │
        ◀───────────────────────────────────────────────┘
```

**Plan** runs at the offload's start and then at the calls of the entry point (F2), but not before the time of a stored wait. A cancelled offload does not wait. Plan decides the next step from a snapshot of `from` and the remaining amount (the requested amount less the value already paid out, B4 invariant 6). The order is that of both shipped wallets: entries that are ready, then all entries, then coins. Each transaction of a step has a deadline of one token period, counted from the start of its step:
- **Pay out** when usable entries cover the remaining amount: it selects them with B3 `select` (`Forms::EntriesOnly`, the remaining amount, `may_take_held_back` as below), and starts their unload into `to` (`PlanInput::Spend` with `Destination::External(to)`).
- **Recycle** when they do not, and the coins of `from` cover the deficit, which is above zero: it takes coins, the largest first, up to the deficit, and starts their recycling into fresh entries of `from` (`PlanInput::Recycle`). It also takes coins that are due for recycling or at the age cutoff, because recycling accepts a coin of any age. A chat payment, a merchant payment and a cheque cannot use those coins. The recycling sweep and an offload cannot take the same coin, because C1 refuses an input that is held. When the sweep was first, the offload waits for the entry the sweep creates. This recycling is the caller's request, so A4's `max_unavailable_share` does not apply to it (F2 invariant 6).
- **Wait(ready_at)** when what is missing is in entries still **waiting**: entries counted as *held back* whose wait ends at a known time (their minimum wait), with `ready_at` the earliest such time. It is the moment from which B1 calls the entry `Ready`. B4 stores `ready_at` (B4 `record_step_wait`), the offload's status is `Waiting`, and the next Plan runs at the first `run_due` at or after `ready_at`. The ring of an entry can fill up before that, and the entry is then ready earlier than the offload goes on. This is accepted, so that a waiting offload is not planned at each block. When an entry that is still *arriving* is missing too, any block can show it, so the offload takes the short wait instead.
- **Wait(next period)** when only a free unload token is missing. A recycle step needs a token later, and none is held for it. If the day's tokens are used up by then, the offload goes on in the next token period instead of failing. B4 stores the start of that period. Because the wait is long, the tokens are read once more before it is stored (D1 `read_again`), and Plan runs again with that number and on the ledger as it is then. While nobody knows how many tokens are free, the unload starts, and its build reads them (D1).
- **Wait(short)** when what is missing is held only by **transient holders**: value counted as *arriving* (still being minted, inside a chain lock, or an input of another operation). It covers entries, and coins that would make up the deficit once they are usable. An entry in a ring whose unloaded count nobody knows counts as arriving too. No time rule can hold for it, but its value is there. B4 stores a wait with no time, the status is `Waiting`, and the next Plan runs at the next `run_due`.
- **Failed** when nothing in `from`, usable now or later, covers the remaining amount. Also when a transaction of the offload has a final result and its stored parameters do not decode. Nobody knows then what it has paid out, and another payout could pay the same amount twice.

**Held-back value (A4).** Plan reads the stored policy's setting for the offload's initiator. When it is `Always`, or `AfterConfirmation` and the offload was started with `confirmed`, held-back entries are usable now (B3 `may_take_held_back`): an entry a recycle step created is paid out once its key is included, without waiting for the readiness rules. Otherwise Plan waits for held-back entries as below. **`needs_confirmation(facts, offload) -> bool`** is the check G1's `offload` makes before B4 `begin`: it holds when the setting is `AfterConfirmation`, `confirmed` is not set, and the entries of `from` that are ready do not cover `amount`. A missing unload token is no reason to ask. It is pure, like the choice of step.

The **deficit** is the remaining amount minus the value of the entries of `from` that are usable now, still waiting, or *arriving*. Recycle takes coins only to cover the deficit. When the deficit is zero but usable entries do not cover the remaining amount, Plan chooses one of the two waits.

**Invariants**
1. **Plan counts arriving entries toward the amount.** An entry that a recycle step just created is *arriving* until F1 has observed it in a ring, and an entry without a known ring cannot be paid out. If Plan did not count it, every pass would recycle more coins for the same deficit.
2. **An unload takes recycled entries only at a later Plan**, once a best block shows them and they are usable, as in both shipped wallets. A reorganisation that drops the recycling only makes the unload wait. After an unload, Plan answers `AwaitResult` until its verdict is final, because the remaining amount is computed from it. So an offload has no dependencies between its own transactions. While a recycling is open, Plan runs and finds its entries *arriving*. The recycling sweep of the same call is planned on the same snapshot, so both can want one coin. C1 refuses the second one, and the next Plan finds the entry that the sweep creates.
3. **Surplus is always reloaded into fresh entries within the same transaction.** If the surplus landed as a free coin, it would link the entries' anonymity set to a fresh account, and preventing that link is the purpose of the recycler.
4. **The step is read from the offload's records**, so after a restart the offload resumes from where its records stand, and the entry point runs Plan for it (F2 invariant 3). **Its end is stored** in B4: Plan's `Done` or `Failed`, or a requested cancellation once the offload's records are stable. Plan never runs after the stored end. A step with a transaction that failed for good also ends the offload. Its rebuild policy has then already retried it until its deadline (C2 invariant 3), so Plan does not register the rest again. The offload ends `PartiallyDone` when an earlier unload delivered value, and `Failed` otherwise, and the layer logs a warning. A cancelled offload ends `Cancelled` once none of its records is open, and Plan starts no step of it any more.

**Top-ups run in steps too.** A `top_up` (G1) records its operation and its deadline, and then runs its first step. The entry point runs the next one (F2) while the top-up has not ended and no load of it is open. A step reads what the funding account holds at the best block:
- **Load everything** that is missing when the account covers it.
- **Wait for the funds** when it does not, for 30 seconds, as both shipped wallets do. A transfer that is still on its way is the usual reason for a short account. B4 stores the end of the wait. When the whole amount arrives earlier, the step loads it at once.
- **Load what the account covers** once the wait has ended: the entries of the missing amount, the largest first, that fit into what the account holds. When not even one fits, the step waits again.

Each load retries by its own policy until the top-up's deadline. What was registered once is never registered again, also when its load was given up, because only the policy retries. The top-up ends once everything was registered and has a final result, or once its deadline has passed. It ends `Done` when all of it was loaded, `PartiallyDone` when a part was, and `Failed` otherwise. After a cancellation no further step runs. A step whose account cannot be read does nothing.

**Verified by** driving the state machine over generated purse states and checking that every cycle terminates and that no path pays out an entry whose ring is unknown.

---

#### F4 · Wallet reconstruction

**Owns** nothing; it repopulates B2. **Band:** effectful. It reads the chain and writes only B2. F4 also says where the installation registry's records live and who appends them; A2 defines the records' format.

F4 rebuilds a wallet from the seed when the durable local state is lost. This is different from what C2 does: C2 decides the outcome of transactions that are still open, while F4 finds assets that the local store no longer knows about. F4 is the behaviour of G1's `reconstruct(op)`, which is the deep search, and of the first scans, which the entry point starts (invariant 5).

```rust
struct ScanConfig {               // part of the layer's configuration, given at start (G1 start)
    first_scan: IndexScan,        // until more than 2,000 empty indices in a row, in batches of 500
    deep_search: IndexScan,       // 10 batches of 500 past the end of the finished scans
    purse_gap: u32,               // consecutive empty purses that end the search for unknown purses: 10
}
// IndexScan: the core's `gap_scan` module (§1)

async fn add_registered_installations() -> Result<(), ReconstructError>;          // adds those the registry lists
async fn run_first_scans(params: ChainParams) -> Result<(), ReconstructError>;    // the first scan of each known installation (invariant 5)
async fn run_deep_search(params: ChainParams) -> Result<(), ReconstructError>;    // G1 `reconstruct`
```

- **`add_registered_installations`** asks the registry for the installations this seed registered, at the finalized block of Asset Hub, and adds every identifier B2 does not know (B2 `add_installations`). The core's `installation_registry` module calls `getCoinageInstallations` for the `//datastore` address and decrypts every record with this seed's key (A2, *The registry's records*). It skips a record that does not decrypt. A failed read is an error, never an empty list. The layer calls it at each start, as the shipped wallet does, until it succeeds once.
- **`run_first_scans`** gives every known installation its first scan, unless it had one. It covers the main purse and every purse the store knows, and then every product purse from zero upwards until `purse_gap` consecutive purses are empty. A purse the store knows is not read twice and starts the count of empty purses again. Each namespace is read until its gap.
- **`run_deep_search`** is an operation with no transaction of its own (B4): it is `Preparing` while it scans and `Done` when it has finished. The user starts it when money is missing. It first adds the installations of the registry, and runs the first scans that are missing. Then it scans the main purse and every purse the store knows under every known installation. It does not look for unknown purses, because that would take minutes for each installation. When the registry cannot be read, it covers the installations B2 knows. When B2 knows none then, it fails, because nothing was searched.
- **One scan at a time.** A deep search waits for the first scans that run. Two scans would save their positions over each other.
- **How a scan runs.** The core's purse scanner, in the `gap_scan` module (§1), walks the purses. It scans the namespace `(purse, installation)` of each purse under up to four installations at the same time. The current installation is not scanned, because B2 knows what it allocated. After each batch, F4 records what the batch holds and then the position of the namespace (B2 `save_scan_position`), so a crash between the two reads the batch again and loses nothing. The position also says how long the current run of empty indices is and whether the namespace held anything, so a scan that goes on counts empty purses correctly. **A position serves only to go on with a scan that was interrupted.** Once a scan has finished, the next one starts at index 0 (B2 `finish_scans`), because a key that was empty then can hold a coin now.
- **Which block.** Each batch is read at the finalized block of its moment, as in both shipped wallets, because a scan can take longer than a node keeps the state of one block. A finalized block below the highest one F1 has seen is refused, because a node that still syncs shows newer coins as absent. Right after a reinstall F1 has seen no higher block, so F4 also refuses a block that is older than 512 seconds by the clock, which is much more than finality takes. The same rule holds for the block of Asset Hub that the list is read at. A phone whose clock is far ahead does not recover until its clock is right.
- **A failed read or write** stops the scan of all installations, because they share the walk over the purses. The scan stays open, and the next one goes on from the positions.
- **Scanning one namespace** reads coins and entries together. An index names one coin key and one entry key, under A2's two trees, and an index is empty only when both are. So one position covers both. The shipped wallets keep a position for coins and another one for vouchers. A space whose counter is far behind the other's is read further than it needs, and nothing is missed. For each batch, F4 derives the consecutive accounts and member keys, reads each of the two kinds in one request, and adopts every index for which the chain returns something and which B2 does not already hold (B2 `record_found_assets`), with the exponent the chain shows (invariant 3). An entry stays a ring member after it is unloaded, because an unload names only the entry's alias, never its member key. So for an entry in a ring, the scan also reads its alias there and skips the entry when the alias is unloaded. An unloaded entry counts as an empty index. A key that holds a coin of another instance counts as used, because this seed did use the key, but the coin is not adopted. An entry of another instance, or one under an exponent the layer does not use, counts as used for the same reason. Adopting never advances a counter, because what F4 finds was allocated by another installation. A first scan of a namespace is done after more than 2,000 consecutive empty indices. The deep search is done 10 batches, which is 5,000 indices, past the furthest index that a finished scan has read. The bounds and the batch size are the shipped wallet's.
- **Found purses** keep their identifier. A found purse that the store does not know is created under the name "Recovered purse N", in the store transaction that records what was found there, and belongs to the user agent itself. When this installation has already given the identifier to a new purse, the found value goes to the main purse, and the value of a closed purse goes to the one it was drained into (B2 invariant 5).
- **An imported installation** (B2) needs no scan rule of its own. Its assets and disclosure marks are already in B2, and its positions are where the app's scan stopped, so a first scan the app had not finished goes on from there.

**Invariants**
1. **Reads are bulk; derivation is not.** One request reads a whole batch, but every index needs its own local key derivation, and the entry side uses the slower scheme. So concluding that a namespace is *empty* costs a full run of batches before any useful answer.
2. **It reconstructs assets, not operations.** A scan cannot rebuild a record, its rows or its dependencies: they live in the store and are lost with it. A transaction submitted before the wipe may still land, and nothing local expects its outputs. Those outputs show up later as assets. The first scan starts at once and does not wait for them, so it misses an output that lands at an index which it has read already. The deep search finds it in the main purse and in every purse that the store knows, because it starts at index 0. An output that lands in a product purse in which the first scan has found nothing is not found on this store, because the deep search does not look for unknown purses. Only the first scan after another reinstall finds it.
3. **Local state that the chain cannot witness is lost, and the value it resets to matters.** One timer exists only locally: the instant an entry's key was first observed included in its ring's root, from which the minimum wait of the readiness rules is counted. It cannot be recovered. Inclusion is a chain event, but it can only be observed when it happens, and a reconstruction comes later. A missing inclusion instant must therefore be read as *now*, not as *long ago*. Treating the minimum wait as over just because nothing records the inclusion would bring back exactly the timing correlation that this wait is meant to prevent. So a reconstructed entry waits again from the moment it is found, and becomes eligible later than it would have, never sooner.
4. **The installation registry is the only thing that survives a wipe, and it is stored on chain.** Each installation is registered after it is created (G3 invariant 4), and F4 reads the registry back. Reconstruction adds every installation identifier it does not already know, and scans each of them except the current one. This is why the seed alone is enough: installation identifiers are random by design, so no derivation can recover them, and a wallet that could not read them back would find only the namespace it had just created.

   The registry is the shipped wallet's, and its format is fixed by compatibility (§5): a seed recovered on one platform must find the installations that another platform registered.
   - **Where.** The *AccountDataStore* contract on Asset Hub [AccountDataStore]: `registerCoinageInstallation(bytes)` appends a record, `getCoinageInstallations(address)` returns them all.
   - **When it counts as written.** The contract's own list proves it. Once a finalized block lists the installation, the write succeeded, also when the block that included it cannot be found.
   - **Who.** A dedicated `//datastore` sr25519 account derived from the seed, mapped for the contract runtime. It pays for the call and the storage deposit in PGAS. The core's `pgas_claims` module (§1) first claims PGAS for it with a ring proof of the user's personhood, and the write depends on that claim. It claims without reading the balance, so a reinstall may claim although PGAS is left. As with the unload tokens, nothing needs funding from outside (D1).
   - **What.** Each record is one installation identifier, sealed as A2 defines (A2, *The registry's records*).

   Anyone who knows the `//datastore` address can count the records, and learn nothing more: the records hold no purse, no index and no amount, and the identifiers are encrypted. The registry also does not reveal the installation node's public key, which A2 requires to stay private: an installation *identifier* is a chain-code segment, not the installation node's public key. Deriving anything under an installation still needs the seed.
5. **An installation that is registered but never scanned looks the same as one that holds nothing**, so scan progress is tracked per installation, and an installation is not considered done until its first scan completes. A failed read of the registry only delays discovery: installations that are known already are still scanned. The first scan covers the main purse, every purse the store knows, and the product purses that the search for unknown purses finds. The deep search does not count as one, because nothing would look for the unknown purses afterwards. The first scans are needed while a known installation has not had one (B2 `unscanned_installations`), and they start at once, as in both shipped wallets. An installation that had its first scan is not scanned again at the next launch. The entry point starts them (F2 invariant 3), under the layer's own scope, and resumes them while they are open: a scan that fails leaves them open for the next call. So a wipe is followed by recovery without any caller, before the rings of forgotten entries expire without being rescued.

**What the registry does not carry, and the consequences.** Three kinds of information are lost with the store. Each leaves a residual risk that the design accepts and does not remove:

**The high-water marks are lost, so the rule for stopping a scan works worse the more the wallet has been used.** A high-water mark records how far an index space was allocated. A consumed index leaves nothing a scan adopts: a spent coin's account is empty, and an unloaded entry's alias is marked unloaded in its ring until the ring is cleaned up. Every namespace therefore becomes sparse from the bottom as the wallet is used, and the sparse part only grows. A scan that stops after a run of empty batches therefore stops at the first long run of consumed indices, and the holder cannot tell a short result from a complete one. The mitigation is to make the scan's bound explicit: the first scan stops after 2,000 consecutive empty indices, and the holder can request a deep search, which reads 10 further batches past where the finished scans stopped, and can be repeated to go further still. Publishing the high-water marks instead would reveal the wallet's transaction count without making anything safer. An imported wallet (B2) brings its counters and its assets with it, so its value does not depend on this rule as long as the store lives.

**The disclosure marks are lost, so a rescan cannot tell an owned coin from a coin whose secret was given away.** An exported coin's account still holds its coin. That is what makes export cheap: a coin that already has the needed denomination leaves under its own secret, with no transaction. The only record that control was shared is the disclosure mark of C1 invariant 4, and that mark is local. So a reconstruction adopts every coin the wallet ever exported, which overstates the balance and can eventually select value that a third party can spend. The alternatives are worse: publishing the marks would reveal exactly which coins were handed over and to how many parties, and moving a coin out of the namespace before disclosing its secret costs one transaction per export. An imported wallet (B2) brings its marks with it, so the risk concerns it only after a later wipe.

**Purse identifiers are lost, and finding them again is possible but expensive.** Nothing on chain lists purse identifiers, and publishing them would link a seed to the products that asked for them. But unlike an installation identifier, a purse identifier is not random: product purses count up from zero (A2). So a reconstruction walks purse identifiers the way it walks indices, and stops after `purse_gap` empty ones. A purse is empty only when it is empty under every known installation. Each candidate purse needs a full scan of coins and entries before it can be called empty (invariant 1), so a wallet without product purses pays for `purse_gap` full scans once. The gap problem at the purse level remains a residual risk: a purse that lies behind `purse_gap` empty ones is not found.

So the first scan recovers the main purse and the product purses with their identifiers, and nobody has to ask for it. A recovered purse belongs to the user agent itself (B2 invariant 5).

A new purse waits for the reconstruction. `create_purse` answers only once the registry's list was read and the first scan of every other installation is done, so a new identifier lies above every identifier found (G1 `create_purse`). An identifier can still recur, when the scan stopped before a purse behind `purse_gap` empty ones. A later scan that covers the identifier then finds the old value, because the store now knows a purse with it. That value goes to the main purse, so the new purse never shows it.

**Verified by** seeding a model chain from a known seed, discarding local state, reconstructing from seed and registry alone, and comparing against the original records, including the adversarial cases: a wallet with several registered installations, one whose live records sit beyond the gap bound, and one containing a previously exported coin.

---
### Band G — Surface
*What the layer above sees: the primitives (G1), the streams (G2) and the start of the layer (G3). Nothing here is durable; G1, G2 and G3 hold the layer's only in-memory state.*

---

#### G1 · The primitive API

**Owns**, in memory, the `TopUpSigner` capability of each top-up that has not ended (invariant 6), kept in the `SharedLayerState` handle, where C2's `prepare` reads it (C2). **Band:** thin surface.

G1 consists of the primitives and the error and event vocabularies. The primitives are: the purse lifecycle (create, query, list, resolve, rebalance, delete), top-up, export, reclaim and import, offload to an external account, the maintenance sweep, and reconstruction.

A payment to someone else is an export on the payer's side and an import on the payee's side. The caller provides the transport between them, for example an RFC-17 cheque or a chat message. Top-up moves value from the external asset into coinage, and offload moves it out; all other primitives stay inside the layer.

**Interface.** The code below is everything layer 1 offers, and it is the one place where the public types are defined. Each line names the component whose rules it follows. `start` returns a `Layer`, and every other function is an operation on that `Layer`. G2 defines how the streams behave, and G3 how the layer starts. The notation is defined in section 2; it fixes the meaning, not a wire format.

```rust
// ---- Vocabulary ----
type PurseId    = u32;        // A2; the main purse is u32::MAX
type Amount     = u64;        // cents (A1); narrowed with a checked conversion at the RFC boundary
type Exponent   = u8;         // a coin is worth 2^e cents (A1)
type Time       = u64;        // from the clock (§1)
type Duration   = u64;
type AccountId  = [u8; 32];   // an on-chain account: a coin's, a funding source, a destination
type CoinSecret = [u8; 64];   // the sr25519 secret controlling one coin account: scalar ‖ nonce in the canonical layout only (invariant 5)
type Signature  = [u8; 64];
type TxHash     = [u8; 32];
struct HashAndNumber { hash: [u8; 32], number: u64 }   // a block

struct OpKey { scope: Vec<u8>, id: [u8; 32] }       // B4: the caller's identity for an operation; the empty scope is the layer's own
enum Retry { Until(Time), UntilDispatched(Time), AfterMint { from: Time }, Never }   // E3's retry policies; UntilDispatched: a rescue's, AfterMint: a reclaim's, both set by the layer
struct Op { key: OpKey, retry: Retry }

enum Started {                 // what starting a long-running operation returns
    New,
    Joined,                    // the key names a live operation with the same arguments (B4)
    Finished(Completion),      // the key names one that has completed (B4 invariant 5)
}

trait StoreTxn {}              // an open transaction on the shared store (store-contract.md)

// ---- Starting ----
struct Interfaces {            // §1's interfaces, supplied by the host
    chain: Chain,              // state reads at a named block, and the runtime version
    durability: Durability,    // the durability layer (§1)
    store: Store,              // the shared store (store-contract.md)
    clock: Clock,              // the current time
    seed: Seed,                // the root entropy, or a handle to it
    installation: Installation,   // the current installation and its registration state: the core's `installation` module
    personhood: Personhood,    // the person whose free tokens pay for unloads (D1)
    registry: Option<Registry>,   // F4 add_registered_installations: the core's `installation_registry` module; none without a registry contract
}
trait Chain {} trait Durability {} trait Store {} trait Clock {} trait Seed {} trait Installation {}   // §1 says what each supplies
trait Personhood {} trait Registry {}
trait Layer {}                 // the running layer; every function below is called on it

fn start(env: Interfaces, config: ChainConfig, scan: ScanConfig, running: Running)
         -> Result<Layer, StartError>;   // G3; ChainConfig: A3; ScanConfig: F4; Running: C2
enum StartError {              // G3 invariant 1
    UndecodableStore,
    Unavailable,               // the seed is unavailable
    Store(String),             // the store failed
}

// ---- Purses ----
fn create_purse(name: String, tag: Vec<u8>) -> Result<PurseId, Error>;     // B2; waits for the reconstruction (F4)
fn query_purse(purse: PurseId) -> Result<PurseInfo, Error>;
fn list_purses() -> Vec<PurseInfo>;
fn resolve_purse(purse: PurseId) -> Result<PurseId, Error>;                // B2: where a deleted purse's value went
fn rebalance(op: Op, from: PurseId, to: PurseId, amount: Amount) -> Result<Started, Error>;
fn delete_purse(op: Op, purse: PurseId, drain_into: PurseId) -> Result<Started, Error>;  // invariant 4

struct PurseInfo { id: PurseId, name: String, created: Time, tag: Vec<u8>, balance: Balance }
struct Balance { spendable: Amount, held_back: Amount, arriving: Amount }   // B2's partition
struct Holdings { balance: Balance, rows: Vec<Holding> }                    // B2 holdings: both from one snapshot
struct Holding {
    asset: Asset,                 // identifies the row across changes
    exponent: Exponent,
    ready: bool,                  // B1 Now
    age: Option<u32>,             // a coin's age as the chain last showed it; none for an entry
    batch_unloaded: bool,         // a coin an unload of this layer created, at age 1
    fungibility: Option<u8>,      // percent (B2 holdings)
}

// ---- Value in and out of coinage ----
fn top_up(op: Op, into: PurseId, amount: Amount,
          funding: TopUpSigner) -> Result<Started, Error>;                 // invariant 6
fn offload(op: Op, from: PurseId, amount: Amount, to: AccountId,
           initiator: Initiator, confirmed: bool) -> Result<Started, Error>;  // F3; Initiator: A4

trait TopUpSigner { fn account() -> AccountId; fn sign(payload: Vec<u8>) -> Option<Signature>; }  // None: the signer declines

// ---- Payments: export on the payer's side, import on the payee's ----
fn export(op: Op, from: PurseId, amount: Amount,
          initiator: Initiator, confirmed: bool) -> Result<Export, Error>;  // coins at once (E3 invariant 4)
fn commit_export(export: OpKey, within: Option<StoreTxn>) -> Result<(), Error>;  // invariant 3; None: a store transaction of its own
fn release_export(export: OpKey) -> Result<(), Error>;                     // invariant 3: never committed
fn reclaim(key: OpKey, export: OpKey, into: PurseId) -> Result<Started, Error>;  // C1 invariant 4: `into` must be open
fn import(op: Op, into: PurseId, coins: Vec<CoinSecret>, unusable: UnusableCoins) -> Result<Started, Error>;
enum UnusableCoins { Skip, Refuse }   // a bad key, or a coin another open claim holds: skip it and claim the rest, or refuse the call
fn importing(coins: Vec<CoinSecret>) -> bool;  // a claim without a stable verdict holds one of them (C1)

struct Export { started: Started, coins: Vec<ExportedCoin> }   // the same coins however often it is joined
struct ExportedCoin { account: AccountId, secret: CoinSecret, exponent: Exponent }
enum ExportStatus {                                           // B1
    NotYetMinted, AwaitingPayee, Claimed { stable: bool }, Reclaimed { stable: bool }, NeverMinted,
}

// ---- Maintenance and recovery ----
fn run_due(now: Time) -> MaintenanceReport;          // F2; called by layer 2's run_due, which is the host's one entry point
struct MaintenanceReport {             // F2 invariant 5: both lists empty means nothing was due
    started: Vec<OpKey>,
    purses_to_check_again: Vec<PurseId>,
    call_again_within: Option<Duration>,   // none: nothing becomes due from the current records
}

fn reconstruct(op: Op) -> Result<Started, Error>;       // the deep search (F4)

// ---- Policy, parameters ----
fn set_policy(policy: PrivacyPolicy);   // re-classifies, migrates nothing
fn asset_unit() -> Result<u128, Error>;        // A3: the external asset's amount in one cent, the instance's unit
fn recoverable() -> Recoverability;            // G3 invariant 4
struct Recoverability { registration: RegistrationState, work_waits: bool }   // work_waits: a transaction waits for the registration
enum RegistrationState { Registered, Pending { since: Time } }                // the `installation` module's
fn recovery() -> Stream<RecoveryState>;        // F4: the first scans after a reinstall
enum RecoveryState { NotNeeded, Scanning, Finished { found: Amount } }

// ---- Following an operation (G2) ----
fn status(op: OpKey) -> Result<Stream<StatusItem>, Error>;   // current item first, then changes
fn completion(op: OpKey) -> Option<Completion>;               // B4 invariant 5
fn cancel(op: OpKey) -> Result<(), Error>;                    // B4 invariant 1
fn balance(purse: PurseId) -> Result<Stream<Balance>, Error>;  // G2 invariant 1
fn holdings(purse: PurseId) -> Result<Stream<Holdings>, Error>;  // under balance's rules
fn export_status(export: OpKey) -> Result<Stream<Vec<ExportedCoinStatus>>, Error>;
fn events() -> Stream<Event>;                                  // changes only, never replayed

struct ExportedCoinStatus { account: AccountId, exponent: Exponent, status: ExportStatus }
struct StatusItem { status: Status, progress: Progress }
enum Status { Preparing, Waiting, Submitted, Settling, Done, PartiallyDone, Failed(Failure) } // B4
struct Progress { settled: Amount, in_flight: Amount, provisional: Amount }   // B4 invariant 6; PartiallyDone's amount is `settled`

struct Completion {                                       // B4
    key: OpKey,
    status: Status,                                       // terminal
    progress: Progress,
    transactions: Vec<Settled>,
    coins: Vec<(AccountId, CoinResult)>,                  // import and reclaim: one per coin
}
struct Settled { hash: TxHash, block: HashAndNumber, consumed: Vec<AccountId>, created: Vec<AccountId> }
                                                          // coins only, never a recycler entry
enum CoinResult {
    Moved,         // import: claimed; reclaim: taken back
    TakenByOther,  // import: sniped; reclaim: the payee claimed first
    Absent,        // never seen on chain while the retry policy allowed: a bad secret, or never minted
    NotClaimed,    // present but unmoved when the operation ended: locked, at the chain's maximum coin age, or smaller than a cent (invariant 5)
    Unusable,      // skipped or not this layer's: a bad key, a coin another open claim holds, or a coin of another instance (invariant 5)
}

// ---- Failures ----
enum Error {                          // failing to start, or a query that cannot be answered
    PurseNotFound(PurseId),           // unknown, closed, or (as a destination) with a deletion open
    MainPurse,                        // the main purse cannot be deleted
    UnsupportedRuntime { check: String },   // A3 validate: the check the current runtime fails (G3 invariant 1)
    NeedsConfirmation,                // A4: the spend needs held-back value the user has not confirmed
    PurseHoldsUnmovableValue,         // invariant 4
    DeletionOpen(PurseId),            // invariant 4: the purse already has a deletion open
    InsufficientFunds { available: Amount },        // B3 invariant 4
    NoUnloadToken,                    // D1 invariant 1
    InputTaken,                       // E3: another registration took an input the request named first
    AmountTooLarge { amount: Amount, largest: Amount },   // E3: a top-up above a million dollars
    InvalidSecret(u32),               // invariant 5: the coin secret at this position is not a canonical key
    UnknownOperation(OpKey),
    KeyReused(OpKey),                 // the key names an operation with different arguments
    ReservedScope,                    // the caller used the empty scope, which is the layer's own
    NotCancellable,                   // B4 invariant 1
    NotAnExport(OpKey),               // commit, release or reclaim on an operation that is not an export
    ExportClosed(OpKey),              // commit of an export already released or ended, or release after the commit
    ExportNotCommitted(OpKey),        // reclaim of an export not yet committed: release it instead
    EmptyRequest,                     // a zero amount, or an import of no coins
    Unavailable,                      // the seed is unavailable, a chain read failed, or the durability layer did not take the request
    Store(String),                    // the store failed
}
enum Failure {                        // why a started operation ended Failed
    Cancelled,                        // B4 invariant 1
    NotCommitted,                     // an export released, or never committed before a restart (invariant 3)
    Refused,                          // the chain refused, and the retry policy allows no more (§1)
    Expired,                          // attempts kept expiring until the retry policy gave up
    NothingMoved,                     // import or reclaim moved no coin; see Completion::coins
    NothingArrived,                   // import: no block showed any of its coins before the deadline (B4)
    GivenUp,                          // a record was given up (C2 invariant 5)
}

// ---- Events (G2) ----
enum Event {
    Resynced,                                     // G2 invariant 5: the first item of every events() stream
    PurseCreated(PurseId),
    PurseDeleted(PurseId),
    PurseMetadataChanged,                         // a purse was created or closed
    Status(OpKey, StatusItem),
    ExportStatus(OpKey, AccountId, ExportStatus),
    Recoverability(Recoverability),               // G3 invariant 4
    NewBlock(HashAndNumber),                           // F1 observed a new best block; the host's entry point may run on it (F2 invariant 2)
}
```

**Behaviour of each primitive.** Every long-running primitive (one that takes an `Op`) first checks its arguments: `rebalance`, `top_up`, `offload` and `export` refuse a zero amount, and `import` an empty list of coins (`EmptyRequest`). It then asks B4 to start the operation under `op.key` or to join the one it already names (B4). Only a new operation goes on to the step described below; a joined one returns `Joined`, and a completed one returns `Finished`. A caller's `op.key` with the empty scope is refused (`ReservedScope`): that scope is reserved for the operations the layer starts itself, the sweeps, offload steps and reconstructions. Every primitive that starts an operation waits until the runtime was checked in this run (G3 `get_latest`), so none is refused because the device is offline, and it fails with `UnsupportedRuntime` only when the runtime fails A3's check (G3 invariant 1). `export` and `offload` also wait until the tracker has an answer for the current token period (D1). A call that is dropped while it waits has stored nothing.

- **`start`** constructs the layer, as G3 describes, and returns only after G3 invariant 5's start sequence has finished. It does not wait for the chain. So no other primitive can be called before the layer accepts operations.
- **`create_purse`** waits until the registry's list was read successfully in this run and the first scan of every other installation is done (F4), so a new purse never gets the identifier of a purse the scan finds. Without a registry contract there is nothing to wait for. It then allocates a purse in B2 and returns its identifier. It emits `PurseCreated` and `PurseMetadataChanged`.
- **`query_purse`** and **`list_purses`** read B2's stored state and balance; they read no chain. A closed purse is not listed, and querying it fails with `PurseNotFound`. A purse with a deletion open is still listed until it closes.
- **`resolve_purse`** returns the purse a purse's value goes to: the purse itself while it is open, otherwise the purse its deletion drains into, followed through repeated deletions until an open purse (B2). It fails with `PurseNotFound` only for an identifier that never named a purse.
- **`rebalance`** moves `amount` from `from` to `to`. Both must be open, and neither may have a deletion open (`PurseNotFound(to)`, `DeletionOpen(from)`). It starts the operation through E3 with `StartRequest::SelectInputs { from, amount, to: SpendDestination::Purse(to), kind: SpendKind::PurseMove, held_back_confirmed: false }`. Whether the value moves by a direct transfer or through the recycler follows A4's `move_through_recycler` (E1).
- **`delete_purse`** refuses the main purse (`MainPurse`), a purse that is unknown or closed (`PurseNotFound(purse)`), a purse that already has a deletion open (`DeletionOpen(purse)`), a `drain_into` that equals `purse`, is not open or has a deletion open (`PurseNotFound(drain_into)`), and a purse holding value that cannot move (`PurseHoldsUnmovableValue`). Otherwise it records in B2 that the purse has a deletion open, with `drain_into` as its target (B2 `begin_delete`), and starts one operation through E3 that moves everything the purse holds into `drain_into`, at once and at each later `run_due` (invariant 4). The operation ends once B2 records the purse closed (B2 `close_purse`), and the layer then emits `PurseDeleted` and `PurseMetadataChanged`.
- **`top_up`** loads `amount` cents into recycler entries of `into`, paid from the funding account in the external asset at the instance's `asset_unit` (A3). It records the operation with its deadline, and F3 loads the amount in steps, so that an account that is short still loads what it holds. Each step starts its loads through E3 with `StartRequest::InputsChosen(PlanInput::TopUp { from: funding.account(), amount, into })`, where `amount` is the part it loads; E1 plans one load per transaction (§6). An account covers a load when it holds, at the best block, the load's value in the external asset. When the account loses money after the step has looked, `prepare` waits (C2 invariant 5), until the top-up's deadline. A load debits the account as `Expendable`, as the shipped wallet's loads do, so it may empty the account. The loads of one funding account are built one at a time, in registration order (E2 invariant 4). `TopUpSigner::sign` is called once per attempt, when E2 assembles it. If the signer declines, the record is given up and the operation ends `Failed(GivenUp)`. After a restart the caller supplies the capability again (invariant 6).
- **`offload`** moves `amount` out of `from` to the external account `to`, through the recycler, in the steps F3 describes. Before B4 `begin`, it fails with `InsufficientFunds` when `from` cannot cover `amount`, counting held-back value and the coins that are due for recycling or at the age cutoff, which an offload may use (F3). It fails with `NeedsConfirmation` when F3's `needs_confirmation` holds, and with `NoUnloadToken` when the number of free tokens is known and too small, also after it was read once more (D1 invariant 1). An offload needs one token for each unload group, and one for each denomination among the coins it has to recycle first. A refused offload stores nothing. F3 starts each step's transactions under the operation's key, and B4 stores the offload's wait and end.
- **`export`** starts the operation through E3 with `StartRequest::SelectInputs { from, amount, to: SpendDestination::Export, kind, held_back_confirmed: confirmed }`, whose `kind` is the initiator's, and returns the coins and their secrets at once, with uncommitted disclosure marks (invariant 3, E3 invariant 4). It fails with `NeedsConfirmation` when E3 does, and records no operation then. Joining an export returns the same coins.
- **`commit_export`** commits the export's disclosure marks (B2) inside `within`, or in a store transaction of its own when `within` is none (invariant 3). Once that transaction is stored, the wait tag of the export is fired, so its minting is built at once (C2 invariant 5). Committing again returns `Ok`. It fails with `ExportClosed` for an export that was released or has ended, and with `NotAnExport` or `UnknownOperation` for any other key.
- **`release_export`** gives up an export that was not committed: its uncommitted marks are deleted (B2 `delete_uncommitted_marks`, B4 `record_release`), its minting records are given up at their next build (C2 invariant 5), and the export ends `Failed(NotCommitted)`. Releasing it again returns `Ok`. After the commit it fails with `ExportClosed`; a committed export is ended by `reclaim`.
- **`reclaim`** takes back the coins of a committed export into fresh accounts of `into`, which must be open. It fails with `ExportNotCommitted` before the commit. It takes the coins that can still come back: those that are on chain or still being minted, and that no live or successful transaction of this layer consumes. So a reclaim of a partly claimed payment takes the rest, and a second reclaim takes what the first one left. It starts the operation through E3 with `StartRequest::InputsChosen(PlanInput::Reclaim { coins, into })`, registered with `Admission::Reclaim` (C1 invariant 4). The caller gives no retry policy, because the layer sets the five minutes itself. A coin not yet minted is waited for and then moved (C2 invariant 5). The result is judged per coin (B4): `Moved` when taken back or never minted, `TakenByOther` when the payee claimed first.
- **`import`** claims each coin into a fresh account of `into`, which must be open. `unusable` says what happens to a secret that is not a canonical key (invariant 5) and to a coin that another open claim holds. With `Refuse`, which cheques and top-ups pass, the whole call fails, with `InvalidSecret(i)` for the secret at position `i` or with `InputTaken`. With `Skip`, which the apps' received payments pass, the import claims the other coins and reports each skipped one as `Unusable`. It fails only when no usable coin is left. It first reads the coins at the best block (F1), so that a claim's output gets its coin's exponent at once when the coin is on chain (B1), and the claim can be built without waiting for the next block. It starts the operation through E3 with `StartRequest::InputsChosen(PlanInput::Import { coins, into })`. A coin not yet on chain is waited for while the retry policy allows. A coin with a negative exponent is left where it is and reported `NotClaimed`, and a coin of another instance is reported `Unusable` as soon as a block shows it (invariant 5). The result is judged per coin (B4).
- **`run_due`** runs whatever maintenance is due at `now` (F2).
- **`reconstruct`** starts the deep search of the main purse and every purse the store knows (F4).
- **`set_policy`** stores the policy in B2 exactly as given (B2 `set_policy`). A policy with values no component could apply cannot be built (A4 `new`), so nothing is refused here. Every reader takes the recycle age from A4's `recycle_age`, so the outer limits hold without changing what is stored. Classifications change with it; no record changes (A4).
- **`asset_unit`** returns the instance's unit from the stored `ChainParams` (G3 `get_cached`).
- **`recoverable`** reports whether the current installation's registration has succeeded (G3 invariant 4), since when it is pending, and whether a transaction waits for it. An app can so tell a user whose payment waits from one who has nothing to wait for.
- **`recovery`** streams how far the first scans after a reinstall are (F4): not needed when there is no other installation, scanning, or finished with the value found. `status` cannot tell this to an app, because the layer starts those scans itself, under a key no caller has.
- **`status`**, **`balance`**, **`holdings`**, **`export_status`** and **`events`** open the streams G2 describes. `status` and `export_status` fail with `UnknownOperation`, `export_status` also with `NotAnExport`, and `balance` and `holdings` with `PurseNotFound`.
- **`completion`** returns an operation's completion once it has ended, and none before (B4).
- **`cancel`** requests the cancellation of an operation (B4 invariant 1). It fails with `NotCancellable` for an export and for the layer's own operations, and with `UnknownOperation` for an unknown key. Cancelling an operation that has already ended returns `Ok` and changes nothing.

Three rules are not visible in the signatures:
- Sweeps and reconstructions that the layer starts itself run under the empty scope, which is reserved for the layer, so their keys never collide with a caller's keys.
- An export that is released, or left uncommitted at a restart, ends `Failed(NotCommitted)`, and its value is back in the purse. Nothing it would have minted was built, because minting waits for the commit (C2 invariant 5). A commit after that fails with `ExportClosed`, so the caller's store transaction carrying the secrets rolls back.
- `Absent` cannot distinguish a bad secret from a coin whose minting never landed. The payee alone cannot see the difference; the payer's export status shows it.

**Invariants**
1. Every long-running primitive returns its handle **before** any attempt of its transactions is submitted. A failure to *start* is returned as an error from the call; a failure of a *started* operation is a terminal item on its status stream. This separation is what makes cancellation possible to express (B4 invariant 1).
2. The surface adds **no status vocabulary of its own**. It reports B4's statuses. Mapping the coinage layer's progress and the durability layer's verdicts onto B4's statuses is a translation, not a second source of truth.
3. **Export has two phases, and the second phase is atomic with the caller's own write.** `export` registers the transactions, reserves their inputs, writes uncommitted disclosure marks and returns the secrets at once (E3 invariant 4). `commit_export` commits the marks **inside the caller's store transaction**, the one in which the caller saves the message or cheque that carries the secrets. Either both become durable or neither does. So there is no moment at which the secrets have left while the coins are still spendable here, and no moment with the reverse. The minting is built only after the commit (C2 invariant 5). Until the commit, the export can be released (`release_export`), and a restart releases it.

   A caller whose records are not in the shared store cannot pass its store transaction. It calls `commit_export` with no transaction, and must follow an ordering rule instead: commit **no later than** the moment it makes the secrets durable anywhere else.
   - Commit first, crash before sending: the coins are marked but nobody has their secrets. They are not lost, but only a caller that still knows the export's key can reclaim them (P1).
   - Send first, crash before committing: a restart releases coins that the payee may still receive, and then both sides spend them.

   Only the second order loses money.
4. A purse being deleted closes **only after the chain confirms** that its value has left, and a purse still holding value that cannot move is refused, not closed with the value still in it. Closing discards records, and if a record is discarded while its account still holds a coin, nobody finds that value again without a full rescan. So the drain takes everything the best block shows in the purse (B3 `Everything`), and each later `run_due` takes what has arrived since. It takes each coin and entry once in a run. When its rebuild policy gives a drain up after one token period, the layer logs a warning, and the next start of the layer drains what is left. From the call on, B2 records the purse as having a deletion open, with its drain target (B2): no new operation may name the purse as its destination (`PurseNotFound`), and a second deletion is refused (`DeletionOpen`). The purse closes only once nothing in it is arriving and no operation that names it as destination is still open, and B2 then records it closed.
5. The export/import pair is the **only** place where coin secrets cross the API, and no primitive returns a key above a coin or an entry in the derivation tree, including the installation node's public key (A2). Export treats a coin that already has the needed denomination as needing no transaction: control passes with the secret. Import keeps a supplied secret only until its claim has ended, because every rebuild of the claim transaction signs with it (C2 invariant 5). An import leaves a coin with a negative exponent (A1), or a coin of another instance (§1), where it is.

   **Every 64-byte sr25519 coin secret is in the canonical layout, and only that layout is read**: a coin secret in an export, an import or a cheque. The canonical layout is the 32-byte encoding of the secret scalar `k` (little-endian, `k < ℓ`, as in A2), followed by the 32-byte nonce. Both shipped apps write and read this layout. A second layout is in use for sr25519 secrets, the ed25519-compatible one, which stores `8·k` in place of `k`, so the same key has two byte forms. Accepting both layouts would be ambiguous: about one in eight byte strings in the ed25519-compatible layout is also a valid canonical key, but for a different key. A secret that is not a canonical key is refused or skipped (`UnusableCoins`), never reinterpreted. The nonce is not checked: a payee accepts any 32 nonce bytes, because a coin's nonce is not fixed by its derivation (A2).
6. Funding for a top-up arrives as a signing capability, not as key material, so the funding account's secrets never enter the layer. The capability does not survive a restart, so the caller supplies it again for each top-up that has not ended. Layer 2 can do that for every top-up a product asked for, because it keeps what the capability needs until the whole top-up has ended (layer 2, J2 invariant 6). A load whose capability nobody supplies waits until its deadline (C2 invariant 5). Nor does the capability outlive its top-up: `run_due` drops the capability of every top-up whose status is terminal, since nothing builds its loads again, and a capability can hold a key a product handed over.
7. **Every exported coin reports its export status** (B1) until the status is final. The export status is how a sender tells a payment that is still waiting apart from one that is lost, and reclaim is only worth attempting for a payment that is still waiting.

**Verified by** checking each primitive against the rules above and the components it points at; that each primitive returns exactly the errors and failures enumerated; and that every status, outcome and event above traces to a state the cited component defines.

---

#### G2 · Subscriptions and events

**Owns** nothing beyond the streams it serves, each with the last value it emitted (§2). **Band:** effectful.

G2 serves G1's six streams: `status(op)`, `balance(purse)`, `holdings(purse)`, `export_status(export)`, `recovery()` and `events()`. Their signatures are in G1's API block.

- **`status`** emits the operation's current `StatusItem` at once, then each change. After the terminal item it closes (invariant 2).
- **`balance`** emits the purse's current `Balance` at once, then each new value. Only on a store that holds no chain parameters yet does the first value wait, until the first runtime check has passed (G3), so a wallet that starts offline for the first time shows no balance instead of zero. A value is re-evaluated whenever a record or an observation changes, at every `run_due` call, and on every new block F1 observes; it is emitted only when it differs from the last one emitted (invariant 1). The stream closes when the purse closes (G1 invariant 4).
- **`holdings`** emits the purse's current `Holdings` (B2 `holdings`) at once, then each new value, under the same rules as `balance`.
- **`export_status`** emits every coin's current export status at once, then each change. It closes once every coin's status is final (G1 invariant 7).
- **`recovery`** emits the current `RecoveryState` at once, then each change.
- **`events`** emits `Resynced` first, then every later change as it is committed (invariant 5). It does not close while the layer runs.

**Invariants**
1. A balance stream **must not be driven by state changes alone.** A balance is computed from records, and some of its inputs change with the clock, for example an entry's minimum wait passing or a coin's lock expiring. So the balance is re-evaluated against the clock and emitted when its value changed, whether or not a record changed. Balances derived from events alone would miss these clock-driven changes. The layer has nothing that wakes it at a given instant (F2 invariant 2), so a change caused by the clock alone is emitted at the next `run_due` call or new block, not at the instant it happens.
2. **Events follow commits, and an event is never the only place an outcome exists.** An event reports a committed change and may be delivered more than once, so a subscriber must tolerate duplicates. A subscriber that is attached learns of a change promptly from the event; one that was not attached reads the same outcome from the records, which are never deleted (B4). So a stream that nobody was listening to loses nothing. An operation's status stream emits its terminal item exactly once and then closes.
3. **A provisional verdict that is later withdrawn appears as a status that goes backwards, and the surface must not hide it.** A caller shown "succeeded" and then "pending" is being told the truth. Keeping the first "succeeded" would report a success that may never happen.
4. The value streams (balance, holdings, operation status, export status and recovery) emit the current value when a subscriber subscribes. The event stream does not, because an event is a change, not a value.
5. Subscriptions do not survive a restart, and callers subscribe again. Every event stream starts with one `Resynced` event, and every event after it is a live change; a caller that needs the state at that point reads it from the value streams. Dropping a subscription never affects the layer.

**Verified by** checking that a clock advance with no record change still emits when a balance moved, and that a terminal receipt is observable by a subscriber attached before termination.

---

#### G3 · Initialization

**Owns**, in memory, what the running layer holds: the interfaces given to `start`, the `ScanConfig`, the runtime version of the latest check and its result. The result, and whether the start sequence has run, are kept in the `SharedLayerState` handle that `start` receives, which C2's plug-ins read (C2). `start` receives the interfaces again, and the check runs again, at every start. B2 stores the `ChainParams` of the last check that passed. G3 is G1's `start`, and it re-checks the runtime when F1 observes a new version. **Band:** effectful.

**`start(env, config, scan, running)`** runs these steps, and returns the `Layer` only after the last one:

```
1. Open       open the store; an undecodable store → StartError::UndecodableStore (invariant 1)
2. Sequence   delete every uncommitted disclosure mark and give up its export
              (B2 uncommitted_assets, B2 delete_uncommitted_marks, B4 record_release);
              open Running                                                   (invariant 5)
3. Check      in the background, after `start` has returned: revalidate at the latest best block;
              a check that could not read the chain is repeated with a growing pause (invariant 1)
```

```rust
fn revalidate(at: HashAndNumber);   // step 3, and F1 when it observes a new runtime version at `at`
fn get_cached() -> Result<ChainParams, UnsupportedRuntime>;   // answers at once when parameters are stored, otherwise waits
fn get_latest() -> Result<ChainParams, UnsupportedRuntime>;   // waits until this run has checked the current runtime
```

**`revalidate`** is the runtime check. It reads the runtime description, the instance record and the maximum coin age at `at` and calls A3's `validate`. When the check passes, B2 stores the new `ChainParams`, which replace the old ones for every later read and build. When it fails, nothing is stored, and the parameters of the last check that passed stay.

**The two reads of the parameters.** `get_cached` serves the reads: balances, classifications, statuses and lists. It answers with the parameters of the last check that passed, also one from an earlier run, so a balance shows at once and stays available during an upgrade. It waits only when none are stored. `get_latest` serves every primitive that starts an operation. It waits until this run has checked the runtime, and waits again after an upgrade until the new runtime was checked. Neither fails because the chain cannot be read. The only error of both is `UnsupportedRuntime`. `prepare` does not wait, and answers no record until the check has passed (invariant 7).

**Invariants**
1. **Fails rather than degrades.** An undecodable local store stops the layer from coming up. An unsupported runtime, or a limit the runtime should publish but does not, stops every operation (`UnsupportedRuntime`). The runtime is checked by A3's `validate` at every start and again whenever F1 observes a new runtime version, not at the first rejected transaction. A missing connection is neither: the layer starts without one and shows the stored balance, and an operation waits for the check. An operation that waits is not stored, so it is lost when the application closes before the check. An app shows a payment as sent only once it is stored. The reason to refuse an undecodable store is not key reuse: treating the store as empty creates a fresh installation (invariant 3), and allocating in a namespace that nothing has used is safe. The reason is that everything else in the store would be silently discarded: transactions in flight, the rows holding their inputs, the marks on disclosed coins, and the purse list. If the layer came up anyway, a store that might still be repaired would be lost for good.
2. The main purse exists as soon as the store does: the migration that creates the ledger's tables creates it (B2). A new store has no other purse. **Nothing runs only at the first start.** The policy of a store without one is *Fastest* (B2 `policy`), and the layer can be stopped and started again at any time.
3. **A fresh installation identifier is created whenever the store names no current installation**, and it becomes the only namespace this instance allocates into (B2 invariant 4). The core's `installation` module does this when the core's services start with coinage on, before this layer starts and without reading a chain. The same identifier is the installation the rest of the host derives keys under, such as NFT purse item keys, so neither this layer nor the NFT purses own it. Each identifier is a fresh random draw of 32 bytes, so no identifier is drawn twice (A2).

   A missing installation is the right trigger only because the store is never restored (§1). Under that obligation, a store that names no installation is a store that has never been written, so creating one when the installation is missing is the same as creating one whenever the store does not continue from an earlier state. Without the obligation, this trigger would not work: a restored store names an installation and carries counters, so no new installation is created, and the instance moves its counters back and derives again items that the original instance already issued.
4. **The current installation is registered on chain** by the core's `installation` module (§1), in the background, and not by an operation of this layer. F4 defines the contract, the write and who pays for it (F4 invariant 4); A2 defines how the record is sealed. The write starts only on the phone that may use the wallet, which the host's device transfer decides. Its rebuild policy retries it without a limit. The policy of the PGAS claim that pays for it does the same. A write that cannot be built waits, for example while the node does not show the claimed PGAS yet. A user in no personhood ring cannot claim PGAS, so the registration and every transaction of this layer wait until they are in one. The core does not check whether the account can pay. An account that has used up its PGAS after a claim therefore waits without an end, which the design accepts, because one claim is worth many times the deposit. When the application closes before the write is stored, the next start of the core's services stores it.

   A registry is configured when the stack the core runs names its contract. The address comes from the signed descriptor alone, and a new address is a new registration. When a registry is configured, C2's `prepare` builds no record until the registration is finalized, so no value reaches the chain under an installation the registry does not list, as in both shipped wallets. A wipe before the registration landed would otherwise lose what the layer placed on chain. Without a registry nothing waits, and the installation is never registered, so the wallet cannot be recovered from the seed alone. Operations start either way, and their records wait to be built (C2 invariant 5). `recoverable()` reports the registration's progress (G1), so the user can be told why a payment has not left yet.
5. **Start sequence.** It is the one ordering rule that the whole design assumes: construct → delete every uncommitted disclosure mark and give up the exports they belonged to (B2 invariant 2, C2 invariant 5) → open `SharedLayerState` → *only then* accept a new operation, which then waits for the runtime check (invariant 1). The middle step cannot be skipped: an uncommitted export left in place would mint coins whose secrets reached nobody, or would keep its inputs held forever. The core creates the durability layer with C2's plug-ins before this layer starts (§1), so the durability layer may already ask `prepare` to build while the sequence runs. `SharedLayerState` is what holds building back: until G3 opens it, `prepare` answers no record (C2 invariant 6).
6. The local store is confidential. The storage layer beneath it encrypts it at rest (store contract, item 5); this layer does not. The store holds the seed or a handle to it, C1's rows, which are more sensitive than the asset records alone (C1 invariant 6), and imported secrets until their claims have ended (G1 invariant 5). Nothing the store holds, and no key the layer derives above a coin or an entry, is written to a log or a diagnostic. The layer logs when an operation starts or ends, when a transaction is built, waits or is sent, and how far a scan is, and no such line names a key, an account or an amount.
7. **A runtime upgrade neither strands nor corrupts registered work.** While the new runtime fails A3's check or was not checked yet, no record is built and none is given up because of the check: `prepare` answers no record, so records wait. A deadline or a cancellation that comes meanwhile takes effect once a check has passed. Attempts already in flight settle by their status. Once a check passes, every later attempt is built with the new `ChainParams`. Records store their call by name (E3) and signed bytes are never stored (§1), so a record registered before the upgrade is built against the new call and origin indices, never against stale ones.
8. **A wallet is imported before the layer starts, and only once.** An import for the installation that B2's import record names changes nothing and succeeds, because the app may have lost its own commit after the core's. When the store has no import record but holds coins or operations, the import is an error: the layer has allocated and may have disclosed coins, and replacing its rows would forget that. So no mark is needed that the layer has started. An import also replaces an identifier that the core created before it, and that identifier joins the other installations.

   An import refuses the whole wallet when a row names an asset the import does not carry, or when two transactions that have not failed consume one asset. A transaction the app submitted keeps its hash and validity window, so the durability layer follows it to its verdict. One that waits to be built is built by C2 from the converted call. It keeps its deadline, and gets one token period from the import if it had none. A scan the app had not finished goes on from where the app stopped (F4).

**Verified by** attempting construction on an undecodable store, and an operation under each check that fails; checking that a start without a connection shows the stored balance and lets operations wait; checking that no primitive is accepted before invariant 5's sequence completes; and, for invariant 7, failing and then passing the runtime check with changed call indices while records wait, and checking that no bytes are built in between and that the next bytes use the new indices.

---

## 5. Alignment with the shipped wallet

Some parts of this design are fixed rather than chosen, because the shipped mobile wallet, the Polkadot app for Android [Android app] and iOS [iOS app], already derives keys from users' seeds and holds real value under those keys. This section compares the design with that wallet.

Where the design departs from RFC-6 or RFC-17, [`rfc-deviations.md`](rfc-deviations.md) records each departure and the RFC amendment that would remove it.

**Bound by compatibility, so they cannot change without a migration:** two separate roots (`//coinage` and `//coinage-ring-vrf`); the main purse as `u32::MAX` rather than `0`; the installation segment as a 32-byte identifier; the coin item junction being soft while every other junction is hard; and the installation registry, meaning its contract, the `//datastore` account and the sealed record format (F4 invariant 4, A2).

The soft coin item junction matters most, because it is a security property, not a naming choice. It was chosen deliberately, for speed: deriving a soft child from a cached parent is one cheap operation, and reconstruction derives thousands of coin indices per namespace. A2 states the condition under which the soft junction is safe, and A2's open question says plainly that this condition needs a cryptographer's judgement.

**Adopted because the wallet's solution is better**, not for compatibility:
- installation-scoped allocation, because a counter does not survive a reinstall, together with the installation registry published on chain, so that the seed alone is enough to find the namespaces of other installations;
- balance as a three-way partition, because overlapping totals hide which total applies;
- a policy interface rather than fixed thresholds;
- rebuilding into the same record, because a new record per attempt would release the inputs between attempts;
- caller-supplied operation identity;
- the rule that a failed read never overwrites a stored value;
- **asset state derived, never stored** (B1), because a stored status drifts away from the transactions it summarises; the wallet first stored a status and later removed it;
- **a durability layer that runs the retry loop** and asks the domain for a decision and for bytes (§1, C2), so that no domain coordinates its own retries;
- **a handoff committed in the caller's own transaction** (G1 invariant 3), so that a cheque and its commit are durable together;
- **background execution while any transaction is open** (F2 invariant 2).

**Matched to the wallet's behaviour**, so that the same privacy setting does the same thing on every host:
- **The three presets** (A4). *Fastest* takes any included entry. *Balanced* takes an entry at 20 percent ring fill or after `10 minutes * 8 / unclaimed`, and *Most private* at 90 percent or after `10 minutes * 16 / unclaimed`. `unclaimed` is the number of ring members not unloaded yet, and the time counts from the key's inclusion in the ring root (B1). The wallet's remote configuration can replace these values. Entries get no random delay.
- **Recycling.** The coins the recycling sweep takes are held back. The sweep's cap counts value still minting and admits a coin while any headroom is left (B1 `coins_due_for_recycling`).
- **The age cutoff of 14** (A3). The iOS app fixes it, and the Android app computes it as two below the runtime's maximum of 16, with 14 as its fallback.
- **Held-back value** is spent only as the policy allows, with the user's confirmation where it says so (E3, F3).
- **The order of selection's strategies** (B3). For a spend the user starts: coins that already sum to the amount, then a split, then every coin with entries for the rest. For an external payment: private entries, then all entries, then coins, the largest first.
- **Unload tokens** (D1). The reserve only stops the recycling the policy asks for. The allowance is read from the chain for the user's collection when it is needed. Ready entries count as spendable however many tokens are left (B2).
- **A load** may empty its funding account (G1 `top_up`).
- **Retries** (C2). Past the deadline a failure is retried only when it was an expiry, and an unload that failed on chain is retried with a new token until the deadline. A waiting transaction ends only when a read after its deadline shows an input absent.
- **The reconstruction scan** (F4) has the wallet's bounds. The shipped deep search starts where the last scan stopped. This one starts at index 0 and goes just as far, so it also finds what landed behind the last scan. It also looks for product purses, which no shipped wallet has.

**Where this design goes further than the wallet:** refusing a chat payment at the start when too few unload tokens are free, where both wallets accept it and send it the next day (D1 invariant 1); reclaiming an unclaimed payment, on request or after a claim deadline (C1 invariant 4); and holding an export's inputs from the moment the export starts, whereas the wallet only checks them at commit and rolls the message back if another payment took them.

**Moving a shipped wallet onto this layer.** The import (B2, G3 invariant 8) copies the wallet's whole state, so the core's tables hold what the wallet's held: its installations and counters, its coins and entries, its disclosure marks, and its transactions with their statuses. No scan is needed, and F4's residual risks of lost high-water marks and lost disclosure marks do not apply. A transaction the wallet submitted keeps its hash and validity window, and the durability layer follows it. An operation of several steps, such as an offload between its phases, goes on in this layer. Two things the wallet never stored get a default: the unload token of a submitted unload is recorded as unknown, and a failure becomes *expired* when the transaction had a hash and *given up* when it had none. The age, the hops and the quality the wallet stored for a coin are not copied.

**What matters for the Android wallet's durability code.** The Android wallet decides its coinage transactions with a completion oracle of its own (`CoinageResourceOracle` and `CoinageRules`) inside a durability engine shaped like the one in §1. Comparing it with C2 shows three points the wallet should check:
- **A coin-origin transaction can be replayed after a failed dispatch.** The wallet records a failed dispatch read in a finalized block as final at once, both when it follows an attempt and when it searches blocks. For a coin origin, the coin is returned and locked, and once the lock has expired the same bytes can be included again while their window is open (§1). If that later inclusion succeeds, the wallet has already freed the inputs and treats the outputs as never minted. This design has the same gap (C2, *Not here*).
- **A failed dispatch can be recorded as an expiry.** The wallet claims *not completed* whenever an input is available, without checking that no failed dispatch shows (C2). This design checks it for a coin, whose lock shows it, and has the same gap for an unload. A token-origin attempt whose dispatch failed is then recorded as expired. The wallet loses no token by this, because each rebuild picks a fresh token from chain state, but its retry decision sees an expiry where the attempt reached the chain.
- **Records waiting to be built are not counted as consumers.** The wallet treats an output as untouched when no submitted record has it as an input. C2 also counts records waiting to be built. This matters only together with the first point: a waiting record whose earlier coin-origin attempt failed its dispatch can still have those bytes included again.

## 6. What this does not decide

- **The upper layer.** Everything above the export and import primitives.
- **Concurrency and ownership.** Whether the coinage layer is driven by one owning task or shared under a lock. C1's registration check prevents conflicting operations either way, and B2 invariant 3 is the only concurrency property anything depends on.
- **Module structure.** A component is a unit of specification and verification, not a code module.
- **How statuses are reached.** That is internal to the durability layer.
- **Storage growth.** Records and their rows are never deleted (C1 invariant 1), so the store grows with every transaction. Compacting old records would have to keep every fact that B1 and A2 still read.
- **Three obligations on the environment**: the shared store (§1), something that invokes the coinage layer periodically (F2 invariant 2), and a subscription surface for continuous observation (F1 invariant 6). The durability layer's background execution covers open transactions only; it does not cover the rings of a wallet with nothing in flight.
- **The layer runs only where the seed is.** It derives every key itself (A2), so it runs on the device that holds the seed: a signing host such as the phone or the command-line host. A host paired with that device runs no coinage layer of its own.
- **One active phone per seed.** The host's device transfer decides which phone may use the wallet, and only that one registers its installation and pays. The layer still copes with another device that spends from the same seed: a coin or an entry that the other device used leaves the balance (B1 *gone* and *unloaded elsewhere*), and a transaction that lost its input ends at its deadline. Two devices that both start operations compete on chain for the same coins, and running them that way is outside this design.
- **The app's own wallet runs on this layer.** A host app's wallet screens (the balance, sending, receiving, the chat's payments) call this layer through the core's native interface ([`native-interface.md`](native-interface.md)), which exposes G1's primitives and G2's subscriptions to the app, and the app runs no coinage engine of its own. Two engines on one seed derive the same keys and compete for the same coins, as two devices do (the item above). So a host turns coinage on in the core only once its wallet screens use that interface, stops running its own engine in the same release, and imports its engine's wallet before the first start (B2, G3 invariant 8).
- **Runtime features left for later.** The coinage pallet [coinage pallet] has features this design does not use, and allows situations this design assumes away. Each item below is a later extension:
  - **Several instances.** The layer serves one instance, fixed by configuration (A3). Serving several means purses that hold coins of several assets and units.
  - **Archived rings.** The chain archives an expired ring and lets its entries be unloaded later from the archive, by a signed call that costs a fee. The layer never makes this call, and nothing else in the core does, so an expired entry counts as out of reach (B1, F2, P1). A wallet that lost entries this way could still recover them once such a call exists.
  - **Other ways to pay for an unload.** The chain also sells unload tokens, for a coin, the native currency or the external asset, and lets an unload pay its fee from the value it unloads. The layer uses only the credential's free tokens (D1).
  - **Negative exponents.** Coins smaller than a cent exist on chain. The layer neither creates nor accepts them (A1).
  - **Direct offboarding.** The chain can turn a coin directly into the external asset, which links the coin's transfer history unless the coin is fresh. Offload always goes through a recycler (F3).
  - **Parameters changed at run time.** Governance can change the maximum coin age and the load deposit without a runtime upgrade. The design assumes they stay as read at connection. The token allowance is read when it is needed (D1).
  - **Batched loads.** The chain accepts several unpaid loads in one call. A top-up makes one load per transaction.
  - **Sponsored instances.** An instance whose loads take a deposit from its pot can refuse a load when the pot is short. The design assumes the configured instance takes no load deposit.
- **The core's top-up check, to replace.** Today's core runtime validates the secrets of an RFC-6 coin or private-key top-up with `sr25519_secret_from_bytes` (in [TrUAPI core], `rust/crates/truapi/src/host_internal/extrinsic.rs`), which tries the canonical layout and falls back to the ed25519-compatible one. That function was written for pairing keys, where a derived public key is checked against the expected one, and was reused for top-ups, where no such check exists. The implementation of this design replaces that check: a top-up's secrets are read in the canonical layout only (G1 invariant 5; layer 2, N2 invariant 4), and a secret in any other layout is refused with `InvalidSource` when the call is made. The pairing keys keep their fallback.

## 7. Composition: why the system properties hold

§4 states what each component guarantees locally. That is not the same as the system being correct: a property below can fail while every component is individually correct.

Each argument names the property, **lists the ways it could fail**, and shows which invariant excludes each way. The list is the important part. A reader who finds a failure mode missing from a list has found a gap in the argument, even if every cited invariant is correct.

---

### P1 · No value is silently lost

*No chain behaviour, host behaviour or interruption makes value the user controlled unreachable unless the user chooses it.*

| How it could fail | Excluded by |
|---|---|
| A coin reaches the age cutoff | Not a loss: the coin can still be recycled (§1), and the sweep recycles every coin at the cutoff whatever the cap or the reserve says (F2 invariant 6; A4's `recycle_age` is at most the cutoff) |
| An entry's ring expires and its value ends in the chain's archive | F2 invariant 1, and F2 invariant 6, which exempts the rescue sweep from the availability cap |
| The rescue waits for a token and its ring expires first | A3 invariant 3: the rescue margin exceeds a token period plus a validity window, so a rescue can wait for the next period. A period with no free token left for a rescue is P10's residual |
| An entry that an ordinary operation holds reaches its ring's expiry | C2 invariant 5: a record that waits to be built gives up at the rescue margin, which frees the entry for the rescue sweep (B1 invariant 2). One with a submitted attempt gets its verdict within one validity window, and A3 invariant 3 makes the margin longer than that |
| Neither sweep ever runs, because nothing invokes the layer | **Not excluded.** F2 invariant 2: while the layer runs and is subscribed, each new block invokes it (`Event::NewBlock`); otherwise invoking the layer is a host obligation, and F2 invariant 2 names the consequence |
| A sweep runs but sees nothing, because observation never supplied the deadline or the age | F2 invariant 5: *cannot tell* is a third outcome, separate from *nothing due* |
| An asset is treated as spent while the chain still holds it | B1 invariant 2, F1 invariant 2 |
| Durable state is lost and the namespaces cannot be found again | F4 invariant 4: the installation registry is published on chain. A2 invariant 1 makes derivation reproducible |
| After a wipe nobody starts a reconstruction, and forgotten entries expire | F4 invariant 5 and F2 invariant 3: the entry point starts the first scans itself while one is missing |
| The store is lost before the registry write landed, so that namespace cannot be found | **Not excluded.** G3 invariant 4 reports the registration's progress, so the user learns that the wallet is not yet recoverable. Nothing guarantees that the registration lands |
| A per-network limit is silently given a default, so a deadline is wrong | A3 invariant 2: a limit the configuration does not give fails the check. Two limits can still be off. The ring lifetime of a network the core does not know counts as 90 days, and if its rings live shorter, the rescue comes too late (A3). The age cutoff falls back to a configured value; P12 states what that risks |
| An installation is registered but never scanned, and reads as holding nothing | F4 invariant 5: scan progress is tracked per installation, and an installation is not done until its first scan completes |
| A reconstruction stops early and reports a short result as a complete one | **Not excluded.** F4 makes the scan's stopping point explicit and offers a deeper scan, which makes a missed asset less likely without excluding it |
| Value under a product purse identifier is not found | **Not excluded.** F4: the first scan walks product purse identifiers from zero and stops after `purse_gap` empty purses, so a purse behind a longer run of empty ones is not found |
| Value is found under a product purse, and no screen of the app shows that purse | B2 invariant 5: the purse comes back as one of its own. G1 `list_purses` lists it with its balance, and the user can move the value with `rebalance` |
| A reclaim leaves behind a coin that is minted late | C2 invariant 5: the reclaim waits for the minting, and its five minutes start only once the minting has ended and a block shows the coin |
| Value lands in a purse that has since been closed, so no balance counts it | G1 invariant 4: once a deletion is accepted, no new operation may name the purse as its destination, and the purse closes only when no open operation still lands value there. C1 invariant 4: a reclaim must name an open purse. B2 invariant 7: a deletion's target is open when the deletion begins, so `resolve_purse` always ends at an open purse |
| A runtime upgrade fails A3's check for longer than an expiring ring's rescue margin | **Not excluded.** G3 invariant 7: while the check fails, no record is built, so a due rescue waits; F2 invariant 5 reports it as *cannot tell*. If no runtime that passes the check arrives before the ring expires, only a paid call could still recover the entries in it (§6) |
| An operation strands its inputs by never terminating | P8 |
| Value is spent to an account the layer then forgets | C1 invariant 1 with E3 invariant 2 |
| A purse is closed while value is still in it | G1 invariant 4: closing discards the purse's records, so the purse closes only after the chain confirms the value has left, and a purse holding value that cannot move is refused |
| The layer itself builds a transaction that destroys value | A5 contract 1: each split conserves value. E1 invariant 3: each unload group's outputs equal its inputs, and the group's own change takes the remainder |
| A transaction submitted before a wipe lands after the reconstruction | **Not excluded** for the first scan, which starts at once. F4: the deep search starts at index 0, so it finds the value in the main purse and in every purse that the store knows, and not in an unknown product purse |
| An export's minting lands although its secrets reached nobody | G1 invariant 3: the commit is atomic with the caller's record of the secrets, or, for a caller outside the shared store, comes before it, and then a reclaim takes the coins back. C2 invariant 5: nothing is built before the commit. A caller outside the shared store that crashes between its commit and its own record is the next row |
| A caller outside the shared store commits an export and crashes before it has recorded the payment | **Not excluded.** The coins stay on chain, but they have left the balance and no screen shows them, because the caller has no record of the payment (native interface, V2 invariant 3). A reconstruction after a reinstall finds them, because the disclosure marks are only local (F4) |
| A caller's own claim of a peer's coin fails for good before the coin lands | **Not excluded.** F2 deletes the secret of a claim that has ended. When the coin lands afterwards, the payee can claim it only if the payer or the product still has the secret. A claim ends only on a read of the best block after its deadline (C2 invariant 5) |

**Seven residuals, and they are of three kinds.** The first kind is an external dependency, and two rows are of this kind. The row in which nothing invokes the layer is the layer's largest external dependency: a host that never invokes the layer loses value once a ring expires, and no invariant here prevents that. The row about a runtime upgrade that fails A3's check is similar: the layer refuses to build against a runtime it cannot check, so it depends on an implementation that supports the new runtime arriving before a ring's rescue margin runs out.

Three residuals follow from the rule that the store is never restored (§1). They are the rows about the namespace whose registration never landed, the reconstruction that stops early, and the product purse identifier that is not found. In each of them, value exists on chain and can be reached with the seed, but a reconstruction does not *find* it. None of them destroys a coin. All except the unregistered namespace stay recoverable by a holder who knows where to look, and each is stated so that a holder can look. Two cases are worse: an entry that is not found is archived when its ring expires, where only a paid call reaches it (§6), and a namespace whose registration never landed cannot be found at all. The design accepted these residuals instead of the alternatives, which F4 describes: publishing high-water marks reveals a transaction count, and publishing purse identifiers links a seed to its products.

The last two residuals concern a payment between two parties: the crash of a caller that keeps its messages outside the shared store, and a peer's coin that lands after its claim has ended. Both are rare, and in both the coin stays on chain.

---

### P2 · No input is consumed twice

*Two operations never spend the same coin or entry, and one operation never spends it twice.*

| How it could fail | Excluded by |
|---|---|
| Two operations select the same asset | B1 classifies an input of a transaction that has not failed as `InUse`; C1 invariant 2 refuses a second consumer at registration |
| An asset is selected and its registration then fails | E3 invariant 1: selection runs inside the registration's store transaction, and C1 checks every input again there; a refusal rolls the whole registration back |
| A coin exported as it is, which no registration holds, is selected by another operation | B2 invariant 2: its mark is checked and written in one store transaction |
| A reconstruction adds a second row for an asset the store already holds | F4: a scan adopts only indices B2 does not already hold (B2 `record_found_assets`) |
| A crash between selecting and registering | E3 invariant 1: selection and registration are one store transaction, which commits completely or not at all |
| A restart forgets which assets are held | B1 invariant 2: the hold is the registration itself, which is durable |
| Two attempts of one operation both take effect | C2 invariant 5: both attempts have the same inputs, so the chain refuses the second |
| Two attempts are live at the same time, and each uses up a token | §1: at most one attempt of a record is live at a time |
| A reclaim and the payee's claim both take the same exported coin | The chain moves the coin once; the side that moves second fails as sniped (C1 invariant 4) |
| A reclaim frees the inputs of a minting that then lands anyway | C2 invariant 5: a reclaim is a transaction that moves the minted coin, and never cancels the minting |
| A cancellation arrives while an attempt is being built | B4 invariant 1: the attempt may still be submitted, and the operation ends according to its status; its inputs stay held while it is in flight (B1 invariant 2) |
| An input is freed while its transaction can still land | B1 invariant 2 |
| A caller repeats a call after a crash, and a second operation spends the same value again | B4 invariant 5: B4's `begin` joins the operation the key already names, or returns its completion; the same key with a different request fails with `KeyReused` |
| An export is committed after it was released, when its coins are free again and may be selected by another operation | G1 `commit_export`: an export that was released or has ended fails with `ExportClosed` |

**No residual.** The argument does not depend on the durability layer being correct in general, only on it never reporting a false stable status, which is part of its contract (§1).

---

### P3 · Crash safety

*An interruption at any point leaves state from which the layer recovers to a state consistent with what actually happened on chain.*

The layer changes durable state in few places, and each change is one store transaction. Everything that happens after registration is handled by the durability layer, whose own records survive a crash.

| Interruption | What is left | Recovery |
|---|---|---|
| Before registration | Nothing | Nothing to do |
| During registration | Nothing, or the complete records and C1's rows | One store transaction (C1 invariant 1) |
| After an export registered, before its commit | Uncommitted marks; records waiting for the commit | G3 invariant 5 deletes the marks and gives the export up; nothing was built (C2 invariant 5) |
| During the commit | Nothing, or the commit together with the caller's record of the secrets | One store transaction (G1 invariant 3); a caller outside the shared store commits first. If it crashes before its own write, the marks stay and the coins are out of the balance (P1) |
| During the import of a shipped app's wallet | Nothing, or the whole wallet | One store transaction (B2). The app may lose its own commit after the core's. The next import changes nothing and succeeds (G3 invariant 8) |
| While an attempt is being built | Nothing durable | The durability layer asks `prepare` again, which rebuilds the transaction from C1's rows and the call stored with the record (C2 `prepare`); the bytes are not stored, since the plug-ins store none (C2 invariant 4) |
| While an attempt is submitted | The record, *submitted* | The durability layer settles it, and the layer reads the outcome |
| While a status is being written | Handled by the durability layer | A stable status never changes once written (§1) |

Four things outside that sequence also survive an interruption: a sweep keeps no schedule state, so there is none to lose (F2 invariant 3); an offload's next step is read from its records, and its wait and end are stored in B4, so the offload resumes at the step its records show (F3 invariant 4); a reconstruction resumes from the scan progress B2 stores (F4 invariant 5); and the plug-ins cannot be in the middle of a write when the process dies, because they never write (C2 invariant 4).

**No residual**, provided the store offers serializable transactions. §1 lists the store as an external interface, so this is a stated requirement on the store, not a hidden assumption about the layer.

---

### P4 · Determinism and conformance

*Two implementations given the same seed, installation identifier, chain, clock and policy produce the same on-chain effects and the same records.*

| Where they could diverge | Pinned by |
|---|---|
| Which account an item names | A2 invariant 1 |
| How an amount decomposes into denominations | A1 `denominations`: the one decomposition with the fewest coins |
| Which records selection consumes | B3 invariant 2, and B3 invariant 1: readiness is computed, not stored |
| How coins are reshaped | A5 contract 5: one plan, defined by the runs of forced exponents, given the counts that B3 invariant 2 fixes |
| How a selection becomes transactions | E1 invariant 5 |
| Which of one account's signed transactions is built first | C2 invariant 5: registration order |
| What the sweeps start, and the ids of the layer's own operations | F2 invariant 3 |
| Which unload tokens are spent | D1 invariant 3: the lowest free slot, one record of the batch after the other. The token therefore also depends on which records the durability layer asks for together, so the claim covers the same calls of `prepare` only |
| The policy values a component works with | A4 `recycle_age`: every reader applies the age cutoff to the stored policy in the same way |
| The validity window and the bytes of an attempt | C2 `prepare`: the period is A3's validity window, which only a top-up's load halves until it ends before the deadline, and the birth block is the finalized block when the build starts. E2 assembles from its arguments alone (E2 invariant 4) |
| The order transactions are submitted in | E1 invariants 1–2: independent transactions have no order to disagree about, and no transaction of this layer depends on another one |
| The installation identifier | An input, not a choice (§1) |

**Residual.** Conformance holds only for the same installation identifier and the same clock, both listed in §1. Two implementations that read the chain at different instants may legitimately differ; the claim covers identical inputs only.

---

### P5 · No derived key is used twice

*No key the layer derives is allocated to a second use, under any sequence of crashes, reinstallations or reconstructions; and no value from before a reinstall becomes spendable by a caller it did not belong to.*

The property is about keys, because A2's reason for forbidding reuse applies to keys. Purse identifiers may recur across installations, because the caller keeps them. A recurring purse identifier is safe for keys because the installation sits below the purse in every derivation path, and B2 invariant 5 makes it safe for value.

| How it could fail | Excluded by |
|---|---|
| A counter is reused within a running instance | B2 invariant 4 |
| A record is deleted and its index allocated again | C1 invariant 1 |
| A counter goes backwards while the store still loads | B2 invariant 4: every field that records what was used is append-only |
| The store fails to load and is treated as empty | G3 invariant 1 refuses to start. Key reuse would not happen here: a store treated as empty gets a fresh installation, so the risk is lost value (P1), not a reused key |
| **The store is lost and allocation restarts at zero** | G3 invariant 3: a fresh installation is created, and B2 invariant 4 confines allocation to it, so the item counter's value no longer matters |
| Two installations collide | G3 invariant 3: each identifier is a fresh random draw of 32 bytes |
| Reconstruction derives new keys in another installation's namespace | B2 invariant 4 and F4: other installations are read, never allocated into, and what is found there never advances a counter |
| A caller presents a purse identifier from before a reinstall | Not a failure. The identifier recurs, but the keys do not, because every path has the installation below the purse (A2) |
| A purse identifier that held value before a wipe is handed to a different caller | G1 `create_purse` waits for the reconstruction, so a new identifier lies above every identifier found. When the scan missed the earlier purse, B2 invariant 5 puts value found later into the main purse, because the identifier already belongs to a new purse |
| **The store is restored from a backup**, so it names an installation already allocated into | §1's obligation on the host. The layer cannot exclude this case, because a restored store is byte-identical to one the layer wrote |

**No residual inside the layer, one obligation outside it.** The obligation is §1's rule that the store is never restored. No invariant can detect a restored store, because any marker the layer writes to recognise one is restored with it. A reinstall does lose which caller a purse belonged to, but that is outside this property: no key recurs, no value changes hands, and the assets stay with the user, in a recovered purse that belongs to the user agent itself.

---

### P6 · Key material does not escape

*No key derived from the seed reaches the caller except as the declared output of an export, and no exported coin is later treated as owned value.*

| How it could fail | Excluded by |
|---|---|
| A primitive returns a key | G1 invariant 5: export is the only path |
| A secret is released for a coin that a reorganisation removes | Permitted and harmless. E3 invariant 4: the secret controls only its output account, which a later attempt creates at the same index, or which is never used |
| An export's secrets reach the caller but never leave the host | G1 invariant 3: until the caller commits, a restart returns the coins |
| The caller sends the secrets and the layer still treats the coins as its own | G1 invariant 3: the commit is part of the caller's own transaction. A caller on another store commits no later than it makes the secrets durable |
| An exported coin is spent again by the layer | C1 invariant 4: the disclosure mark. Its one exception, reclaim, moves the coin to an account whose secret was never disclosed, which ends the payee's control instead of sharing it |
| **Reconstruction re-adopts an exported coin**, because the mark is local state | Not excluded. See the residual below |
| The installation node's public key leaks, so a disclosed soft-derived coin secret lets someone recover the parent secret | G1 invariant 5: no primitive returns it. G3 invariant 6: nothing logs it. F4 invariant 4: the registry publishes only the installation identifier |
| The store discloses keys or links | G3 invariant 6 with C1 invariant 6 |
| Key material enters the layer and is kept | G1 invariant 6: top-up funding arrives as a signing capability, never as a secret. The key of a product's top-up is kept above this layer, encrypted, until the whole top-up has ended (layer 2, J2 invariant 6). G1 invariant 5: an imported secret is kept only until its claim has ended |

**Two residuals.** First, the soft coin junction is safe only if the installation node's public key stays private (A2), and A2's open question records that this rests on a reading of the cryptography, not on a proof. It is the one place where this argument ends in something unproved. Second, a reconstruction after a wipe cannot know which coins were exported, because the disclosure mark is local and publishing it would name those coins (F4). Such a wallet overstates its balance and may select value that a third party can also spend. Both residuals are stated; neither is closed.

---

### P7 · The layer does not degrade its own anonymity

*Nothing the layer stores, reports or does reveals a link that the recycler hides.*

| How it could fail | Excluded by |
|---|---|
| The durable record shows which inputs produced which outputs | C1 invariant 6: the rows hold indices, and each attempt's hash, kept beside them, is protected by the store's encryption at rest (G3 invariant 6) |
| A completion links an unload's outputs back to the entry it consumed | B4: a completion names the coins a transaction consumed and created, never a recycler entry |
| An offload's completion links the coins it recycled to its destination | B4: an offload's completion lists only the transactions that pay out |
| One transaction mints into two purses, linking them | E1 invariant 3 |
| Diagnostics or logs reveal that link | G3 invariant 6 |
| A key is reused, linking new activity to old | P5 |
| A load is linked to its unload by timing | A4's time rule, as far as the policy sets one; the layer adds no random delay, as the shipped wallet adds none |
| A reconstructed entry loses its timers and becomes spendable immediately | F4 invariant 3: a missing inclusion instant reads as *now*, so the entry waits again instead of being treated as ready |
| An entry is spent from a ring too small to hide it | A4's rules, applied in B1 invariant 3: an entry waits until its ring is full enough, or for a time that grows as fewer unclaimed members are left. **Accepted:** in a ring that stays small, time alone makes the entry ready, as in both shipped wallets (B1) |
| A product decides to spend entries below that threshold | B1: only the user's policy can allow it; no primitive accepts a caller's request for it |
| The rescue sweep's exemption from the availability cap is used as a general bypass | F2: the exemption applies only to the rescue sweep, which unloads entries only into fresh coins of the purse they belong to, never to a payee |
| Offload surplus lands as a fresh coin, linking the entry set again | F3 invariant 3, which A3 invariant 3's per-load cap always makes possible |
| An offload silently uses a weak anonymity set | B1: only if the user's policy lets such entries be spent, never because a product asks |
| Recycling a coin only to spend it again gains nothing but looks private | B3 invariant 2: a spend for a product takes entries, which are already private, before coins |
| A product makes the layer spend value that is still gaining privacy | A4: held-back value is spent only as the user's policy allows, and `AfterConfirmation` asks the user first (E3, F3, G1 `NeedsConfirmation`); a product can only ask |
| A move between purses links the two purses' coins on chain | A4 `move_through_recycler`: `rebalance` and `delete_purse` move value through the recycler when the user's policy says so (E1 `plan`); a direct move is the user's choice, never a product's |

**Residual.** The layer's own behaviour is covered. Correlation by an observer who analyses the whole chain is out of scope.

---

### P8 · Every operation terminates

*No operation stays open indefinitely while holding inputs the user cannot recover.*

| How it could fail | Excluded by |
|---|---|
| A transaction is neither included nor expired | E2 invariant 3: every transaction is mortal, which bounds the durability layer's search |
| A status never becomes stable | The durability layer's contract (§1): every transaction is mortal, so a transaction that cannot take effect is eventually judged failed. C2's oracle proves that from the finalized block alone, so it does not matter whether a node still has the old blocks. C2 names the two cases it cannot prove |
| The retry policy rebuilds forever | C2 invariant 3: a failure that would repeat on the same inputs is not retried indefinitely. Every transaction that spends a coin or an entry has a deadline (E3), and past it only an expired attempt whose inputs are still on chain is built again |
| An export is never committed and holds its inputs | G1 invariant 3: `release_export` releases it, and a restart gives it up (G3 invariant 5) |
| A multi-step offload loops forever | F3 invariant 1: each Plan re-reads the chain, so the loop is driven by changing chain state. Between steps the offload is `Waiting`, with its wait stored in B4 (B4 `record_step_wait`), so it stays cancellable (B4 invariant 1) |
| An operation is stuck because the transaction that creates its input is stuck or has failed | C1 invariant 5: a spend waits for the coin, not for the transaction, and C2 invariant 5 ends it at its deadline when the coin is absent |
| An operation waits for inputs that never become usable | C2 invariant 5: a record ends at its deadline when an input is absent. B4 invariant 1: `Waiting` is cancellable, so the caller can stop waiting earlier |
| A reclaim waits forever for a coin whose minting never progresses | C2 invariant 5: the minting ends at its own deadline. The reclaim then ends at once when the minting failed, and otherwise five minutes after the minting has ended and a block shows the coin, if the coin is gone by then |
| A top-up waits for a funding signature that a restart took away | G1 invariant 6: the caller supplies the capability again after a restart. Without it, the load waits until its deadline and then ends (C2 invariant 5) |
| An unload waits for a free token that never comes | D1 invariant 1: the tokens are counted at the start. A rebuild that finds none ends at its deadline, or earlier when an entry's ring comes within the rescue margin (C2 invariant 5) |
| A reshaping payment builds a chain of dependent transactions that must run one after another | A5 contract 3: no split consumes another split's output, so the plan submits in one round and has no chain to stall |
| No verdict can be reached because an output cannot be attributed to one operation | C1 invariant 3: every output identifier is fresh, which is what lets chain state answer the question at all |
| A runtime upgrade fails A3's check, and registered records wait | G3 invariant 7: `prepare` answers no record, so a deadline or a cancellation that comes meanwhile takes effect once a check has passed. An attempt in flight settles by its status |
| A rescue keeps failing until its ring has expired | F2: a rescue runs under `UntilDispatched(the ring's expiry)`, so it ends at that time at the latest. After a failed dispatch it ends at once, and F2 tries again in the next token period |

**Two residuals.** First, termination depends on the host invoking the coinage layer, the same dependency as P1's row in which nothing invokes the layer. An operation in `Waiting` on a host that never invokes the layer does not progress, though it stays cancellable. Second, nothing is built until the installation's registration has succeeded (G3 invariant 4). The PGAS claim that pays for it can stay without a result for good, when the application closes after sending it and later no node can show its block. The registration then never starts, and every operation ends at its deadline or stays *waiting to be built* until it is cancelled. The design accepts this.

---

### P9 · The balance never overstates controlled value

*A displayed spendable figure never exceeds what the user controls and could spend, apart from the limit of free unload tokens.*

| How it could fail | Excluded by |
|---|---|
| A lagging read zeroes or inflates a holding | B2 invariant 6: a best block below the highest finalized one changes nothing. A node that is behind by less can still show an older best block, and the next block corrects the balance |
| A coin counts, and a reorganisation then removes it | Accepted. F1 acts on best blocks, as both shipped wallets do, and the next block takes the coin out of the balance. No transaction can spend it by then, because the transaction names the coin (C2 invariant 1) |
| A coin or an entry that another device has used still counts | B1: it is *gone* or *unloaded elsewhere* and counts in no bucket |
| A never-observed record counts as spendable | B1 invariant 1 and B2's partition: it counts as *arriving* |
| An entry not yet included in its ring root, or in a degraded ring, counts as spendable | B1 invariant 4 and B1 `classify_purse`: an entry not yet included counts as *arriving*, and an entry for which no readiness rule holds counts as *held back* |
| A reserved or in-flight record counts as spendable | B2's three-way partition |
| An input and the outputs it becomes are both counted | B2: an input is in no bucket; only the operation's outputs count |
| Entries count as spendable although no token can unload them this period | **Accepted.** The balance does not depend on tokens, as in both shipped wallets. A send that needs more tokens than are free is refused with `NoUnloadToken` before anything is written (D1 invariant 1), and the app tells the user that the day's free transfers are used up |
| An expired entry still counts | B1: `Expired` counts in no bucket |
| An import counts a coin at the value its sender declared | B1: a peer's coin counts nowhere, and the import's output counts at the exponent observed |
| A chain-locked coin is shown as spendable | B2's partition places it in *arriving* |
| A record becomes spendable as time passes, and the displayed figure goes stale | G2 invariant 1 |
| A threshold is evaluated against a stale classification | B1 invariant 3: readiness and selectability are functions of the current time, never cached |
| A holding is counted at one block height and its spend at another | F1 invariant 5: every `BlockReads` value is read at one block, and B2 `record_observations` stores it in one store transaction |
| A failed read resolves optimistically | B2 invariant 6: F1 reports it as `ReadFailed`, and the last stored value stands, neither the optimistic nor the pessimistic value |
| A negative exponent is truncated rather than refused | A1 invariant 1: A1 `exponent` refuses it when a coin value is read, because truncating misstates the balance. An import leaves such a coin where it is (G1 `import`) |
| Reconstruction adopts coins the layer does not solely control | Not excluded. This is P6's residual: the overstatement is toward *spendable* |

**Two residuals.** One is P6's: a reconstruction that re-adopts an exported coin counts it as spendable. The other is the token limit: ready entries count as spendable also on a day without a free token. Otherwise any error is in the safe direction: the partition may *understate* the balance while a read is lagging. B2 accepts this deliberately, because a spend must lower the displayed figure at once.

---

### P10 · Unload-token accounting is sound

*No token is spent twice, and no allowance is left unusable.*

| How it could fail | Excluded by |
|---|---|
| Two operations present the same token | A build picks only from D1 `free_tokens`: unused on chain, and presented by no submitted or settled record. It gives no token to two records of the same batch (D1 invariant 3). The attempt and its token are stored in one write (C2 `prepare`) |
| A token already consumed on chain is presented | D1: a token that an attempt without a known outcome presents is not free |
| A partial plan spends tokens and then fails | D1 invariant 1 |
| A retry silently uses up the allowance | **Not excluded**, see the residuals. An unload that keeps failing on chain is retried until its deadline and uses one token per try, as in both shipped wallets. A rescue uses one token per token period (F2) |
| A token's use is recorded separately from the chain's view, and the two disagree | E2 invariant 2: assembly writes nothing; whether a token was spent is read from the attempts and from the tracker's last answer (D1) |
| A token spent outside this store, before a wipe or by another device, is presented again | D1: a build reads the used tokens from the chain before it picks one |
| A rebuild presents a token that its failed attempt already spent, or one of a period that has ended | C2 `prepare`: each build picks a new token from the slots that are free in the current period |
| Recycling creates entries that no remaining token can unload | D1 invariant 2: while the free tokens are no more than the reserve, the recycling sweep admits no coin |

**Two residuals, and they are about capacity, not accounting.** First, an unload whose dispatch keeps failing can use up the day's tokens. The pauses between its tries grow from 5 seconds to 10 minutes (§1), so a deadline of six hours allows about 40 tries, and other sends are then refused for the rest of the day. Second, every operation may take any free token, so the rescue sweep is guaranteed none (D1 invariant 2). If the user's own unloads take a period's tokens, or more rings reach their rescue margin within one period than free tokens remain, the remaining rescues wait for the next period. A3 invariant 3 gives each rescue enough time for one such wait. So if rings keep reaching their margin while the tokens are used up, entries can be lost. F2 reports such a rescue as *cannot tell* (F2 invariant 5), so the loss is never silent.

---

### P11 · No outcome is reported as more settled than it is

*Nothing the layer tells a caller, whether a status, a receipt or a released secret, claims more finality than the verdict behind it supports.*

Several components each enforce part of this property. Stating it as one property makes them follow one rule instead of separate conventions.

| How it could fail | Excluded by |
|---|---|
| A provisional success is kept on display, so a later withdrawal is hidden | G2 invariant 3: the regression is shown, because it is what actually happened |
| An asset is classified spent, or an input freed, on a provisional status | B1 invariant 2 |
| The oracle concludes completion from an absence that has another explanation | C2 `proven_completed`: an absence counts only for settled inputs (rule 3), and an unknown read proves nothing (invariant 2) |
| The oracle concludes that a transaction did not take effect, although it did | C2 invariant 2: *not completed* rests only on facts that cannot reverse, never on the absence of an alias state, and on the absence of an entry only while no ring can have been cleaned up |
| A failed dispatch is recorded as an expiry, so a spent token counts as unused | C2 `prepare`: each build reads at the best block which tokens are used, so it never takes that one again |
| `Settling` is treated as terminal | B4 invariant 2: provisional and never final |
| A receipt cites a block that can still be reorganised | B4 invariant 4: only stable outcomes, and only finalized block references |
| A secret released before its coin is stable is read as payment made | B1: the coin reports *not yet minted*, and B4 keeps the export open until a stable verdict |
| An export reports a claim that a reorganisation takes back | B1: `Claimed` is final only once the minting is final and a finalized block at or above the minting's block shows the coin absent; `Reclaimed` is final once the reclaim is stable |
| The surface invents a status the layer cannot justify | G1 invariant 2: the surface has no status vocabulary of its own |
| The layer concludes from chain state that a transaction of its own happened | F1 invariant 3: only the durability layer answers that question. B1's *gone* says only that a coin that was there is not there any more, and it is computed, so it is taken back when the coin returns |
| A waiting transaction is ended by a read that a reorganisation takes back | Permitted. C2 invariant 5: only a transaction with no attempt in flight ends this way, so nothing of it can land, and its other inputs are free again |
| A bound is reached and reported as a failure | C2 invariant 5: not answering is not a verdict; the record stays waiting to be built |
| A transaction is built on an input that a reorganisation then drops | C2 invariant 1: the transaction names the input, so it cannot take effect on a chain without it. It expires, and the record waits again |

**One residual, and it is deliberate.** E3 invariant 4 releases coin secrets as soon as the registration naming their accounts is durable, so a payment can be sent without waiting for proving or finality. A payee may then hold a key to a coin that never comes into existence. This is not an overstatement as long as nothing reads the release as success, and B1 and B4 ensure that: the coin reports *not yet minted*, and the export does not settle early. Every other row of the table stays excluded: releasing early marks nothing spent and frees no input.

---

### P12 · The layer does not build transactions the chain will refuse

*A transaction the layer constructs is one the runtime accepts, except for conditions the layer cannot observe when it builds.*

This property is about more than efficiency. §1 says what a refusal costs: a token origin loses the token and nothing is restored. So a layer that builds transactions the chain refuses wastes the token allowance, and P10 and P1 are affected.

| How it could fail | Excluded by |
|---|---|
| A runtime change silently points a call or an origin at something else | A3 invariant 1: calls and origins are looked up by name, never by position, and a missing name fails `validate` |
| A record registered before a runtime upgrade is built with stale call or origin indices | G3 invariant 7: a record stores its call by name (E3) and signed bytes are never stored (§1), so every attempt after the upgrade is built with the new `ChainParams`. While the new runtime fails the check, `prepare` answers no record |
| An incompatible runtime is discovered only at the first rejection | G3 invariant 1: the runtime is checked at every start and again whenever F1 observes a new runtime version (G3 `revalidate`), and nothing starts or is built before a check has passed. A3 invariant 3: the check includes the relations between limits |
| A membership proof is built against the wrong ring revision | E1 invariant 3: all entries of an unload are in one ring. C2 `prepare` (E2): the ring's members and its revision come from one block, and every proof of the unload uses them |
| A coin at the age cutoff is split, or exported for a claim the chain will refuse | B1: selectability requires an age below the age cutoff, also for coins a split mints for an export. The cutoff is two below the runtime's maximum coin age. **Residual:** when the maximum cannot be read, the cutoff is the configured fallback (A3), and on a runtime whose maximum is less than two above the fallback the chain refuses such transactions |
| A membership proof is built for a key not yet included in the ring root | B1 invariant 4: the included count is compared against the paged position, not against the position alone |
| A transaction exceeds a per-transaction chain cap | E1 invariant 4: caps are enforced before anything is derived, and an over-cap unload group is split across transactions |
| An origin's specific rules are applied at one call site and missed at another | E2 invariant 1: one construction path per origin |
| Two transactions of one signing account use the same nonce | C2 invariant 5: one transaction at a time per account. E2 invariant 4: each reads the nonce after the previous transaction is stable |
| The declared validity window disagrees with the encoded one | E2 invariant 3, and C2 `prepare`, which returns the window encoded in the bytes together with the bytes (`Build::Ready`). A disagreement would also make the durability layer answer about a different transaction |
| A split plan needs a split of a split, which exceeds what one transaction can do | A5 contract 3: no split consumes another split's output. Contract 4: outputs per split stay under the chain's cap, which relies on A3 invariant 3 |

**Residual, and it is why the property says "except".** The chain can refuse for conditions that did not exist when the bytes were built, such as a race with another spender or a changed fee. The retry policy accounts for that (E3), and §1 tells it what a refusal costs for each origin. The claim is that the layer adds no refusals of its own, not that refusals cannot happen.

---

### P13 · A caller can always find out what happened

*Every operation's outcome can be found by the caller that started it, however the caller was interrupted in the meantime.*

P11 is about soundness of reporting: nothing is claimed that the verdict does not support. P13 is about completeness: the outcome exists somewhere the caller can reach, not only in a notification that the caller had to be present to receive.

| How it could fail | Excluded by |
|---|---|
| The caller was not subscribed when the terminal event was emitted | B4's completion, read from records that are never deleted. G2 invariant 2: the event is never the only copy |
| The caller crashed and cannot tell whether it ever called | B4 invariant 5: re-issuing the same pair returns the completion instead of executing a second operation |
| A caller reuses a key for a different request and reads another operation's outcome as its own | B4 `begin`: a key that names an operation of a different kind or with different arguments fails with `KeyReused` |
| A caller's key collides with one of the layer's own operations | B4 and G1: the layer's own operations use the empty scope, and G1 refuses it from a caller (`ReservedScope`) |
| A retried commit, release or cancellation is reported as a failure, although the first call took effect | G1: committing or releasing an export again returns `Ok`, and cancelling an operation that has already ended returns `Ok` and changes nothing |
| An event is missed, or delivered twice | G2 invariant 2: events follow commits, a subscriber absorbs a duplicate, and a missed event loses nothing, because the facts it reports are still stored |
| A status stream never terminates, so the caller waits forever | G2 invariant 2: the terminal item is emitted exactly once, and then the stream closes |
| A failure to start cannot be told apart from a failure of a started operation | G1 invariant 1: a failure to start is an error from the call; a failure of a started operation is a terminal item on the stream |
| A partly successful operation is reported as a plain failure | B4 invariant 3: `PartiallyDone(amount)`, with the amount read back from the records |
| Subscriptions are lost at restart with no way to resynchronise | G2 invariant 5: callers re-subscribe, and every event stream starts with one `Resynced` event, after which every event is a live change. G2 invariant 4: the value streams send the current value when subscribed; the event stream does not, which is why the completion exists |
| The caller is told a selection failed but not what to do | B3 invariant 4: selection fails only for lack of value or of unload tokens, and G1's error says which: `InsufficientFunds` (the purse needs funding, or its value is still being minted) or `NoUnloadToken` (a later period's tokens are needed) |

**No residual.** Records are never deleted (C1 invariant 1), so an outcome stays readable for as long as the store exists. The cost is a store that grows with every transaction (§6).

---

### What this section does not establish

1. **It is an argument, not a proof.** The lists are a human judgement about what can go wrong. Anyone can refute one by naming a failure mode it misses.
2. **These residuals are substantive.** Each is named at its property, and they fall into four kinds.

   *Obligations on the environment*: the host must invoke the layer (P1, P8), a node must be able to show the block of the registration's PGAS claim (P8), and each period's free tokens must cover the rescues that fall due in it, after the user's own unloads and their retries (P10). No invariant can enforce these. A new runtime must also be supported before a ring's rescue margin runs out, because the layer builds nothing while the runtime fails A3's check (P1, G3 invariant 7).

   *Consequences of the store never being restored* (§1): a reconstruction may not find every namespace, may stop too early, and may not recover a product purse (P1); it cannot know which coins were exported (P6, inherited by P9); and a product purse comes back without its owner (§1). The assets of such a purse stay in it, and it belongs to the user agent itself (B2 invariant 5).

   *Trade-offs taken knowingly*: coin secrets are released before their coins are stable (P11), the chain may refuse a transaction for conditions that arose after it was built (P12), ready entries count as spendable without a free token (P9), and a crash of a caller outside the shared store, or a peer's coin that lands too late, can leave a coin that no balance shows (P1). The properties name what bounds them.

   *One unproved claim*: the cryptographic argument behind A2's soft coin junction, on which P6 relies. It is the only residual here that is not a knowing trade-off: it is an argument without a proof, and this document records no review of it (A2's open question).
3. **The durability layer's own correctness is assumed**, as §1 says: its guarantees on statuses, at its boundary. Every argument that cites a stable status relies on those guarantees; none relies on how the durability layer reaches a status.

## 8. References

Each entry names a specification, or, where no specification exists, the implementation that defines the behaviour, with the exact version or commit this design was checked against.

*Specifications.*
- [BIP-39] Mnemonic code for generating deterministic keys: https://github.com/bitcoin/bips/blob/master/bip-0039.mediawiki
- [FIPS 180-4] Secure Hash Standard, SHA-512: https://csrc.nist.gov/pubs/fips/180-4/upd1/final
- [Merlin] Merlin transcripts, built on STROBE-128: https://merlin.cool
- [RFC 7693] The BLAKE2 cryptographic hash: https://www.rfc-editor.org/rfc/rfc7693
- [RFC 8018] PKCS #5 v2.1, PBKDF2: https://www.rfc-editor.org/rfc/rfc8018
- [RFC 8032] Edwards-Curve Digital Signature Algorithm (EdDSA), section 5.1.5: https://www.rfc-editor.org/rfc/rfc8032#section-5.1.5
- [RFC 8439] ChaCha20 and Poly1305 for IETF protocols: https://www.rfc-editor.org/rfc/rfc8439
- [RFC 9496] The ristretto255 and decaf448 groups: https://www.rfc-editor.org/rfc/rfc9496
- [SCALE] The SCALE codec, in the Polkadot Protocol Specification: https://spec.polkadot.network/id-cryptography-encoding#sect-scale-codec
- [RFC-6], [RFC-17], [RFC-0010], [RFC-0021] The TrUAPI RFCs with those numbers, in https://github.com/paritytech/host-rust-core under `docs/rfcs/`: `0006-payments.md`, `0017-coinage-payment.md`, `0010-allowance.md` and `0021-payment-topup-coins.md`

*Implementations.*
- [AccountDataStore] The installation registry contract, as the Android app calls it: `feature/coinage/impl/src/main/java/io/paritytech/polkadotapp/feature_coinage_impl/data/dataStore/AccountDataStoreContractCoder.kt` in [Android app]. The app reads the contract's address from its remote configuration key `account_data_store_config`.
- [Android app] The Polkadot app for Android: https://github.com/paritytech/polkadot-android-community, checked at commit `e34b2262`.
- [ark-vrf] The `ark-vrf` library, version 0.5.1, function `Secret::from_seed` in `src/lib.rs`: https://crates.io/crates/ark-vrf/0.5.1
- [coinage pallet] The coinage pallet of the runtime: https://github.com/paritytech/individuality-community, directory `pallets/coinage`, checked at commit `7137a05`.
- [durability engine] The durability engine of the TrUAPI core runtime: [TrUAPI core], `rust/crates/truapi/src/durable.rs` and the directory `rust/crates/truapi/src/durable/`.
- [iOS app] The Polkadot app for iOS: https://github.com/paritytech/polkadot-ios-community, checked at commit `b2f32fd7`.
- [schnorrkel] The reference implementation of sr25519: https://github.com/w3f/schnorrkel, files `src/derive.rs` and `src/keys.rs`.
- [sp-core] Substrate's `sp-core` library, the conversion of a path segment into a `DeriveJunction` in `substrate/primitives/core/src/crypto.rs` of https://github.com/paritytech/polkadot-sdk.
- [TrUAPI core] The TrUAPI core runtime: https://github.com/paritytech/host-rust-core
- [verifiable] The ring-proof library: https://github.com/paritytech/verifiable, at commit `1f9f675` in the Android app and `19b03de` in [TrUAPI core]. Both versions compute an entry's secret with [ark-vrf] 0.5.1.
