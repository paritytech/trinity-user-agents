---
title: "Coinage native interface"
status: "Draft"
---

# Coinage native interface

The native interface is how a host app's own screens use layer 1 ([`coinage-layer-components.md`](coinage-layer-components.md)): the wallet screens (balance, top-up, offload, recovery) and the chat's payments. It is a thin surface over layer 1's primitives (layer 1, G1) and streams (layer 1, G2), exposed to Swift and Kotlin through UniFFI. Products never use it; they use layer 2 ([`layer-2-components.md`](layer-2-components.md)).

It has three components: turning coinage on (V1), the handle the app's screens call (V2), and the import of the wallet the app's own coinage engine held (V3).

In this document, the **app** is the native host app, Android or iOS, that embeds the core. The **runtime** is the core's `NativeTrUApiHostRuntime`.

## 1. What the native interface does not own

| Interface | What it supplies |
|---|---|
| **Layer 1** | Every primitive, stream, type and error (layer 1, G1 and G2), and what an imported wallet means once the layer runs (layer 1, B2 and G3 invariant 8). The native interface adds no vocabulary of its own beyond V1's errors, V2's handle and observers, and V3's description of the app's state |
| **The app's chat** | The transport and encryption of payment messages, and the store the messages are kept in. That store is not the core's store (V2 invariant 2) |
| **The app's screens** | Asking the user to confirm a spend that layer 1 answers with `NeedsConfirmation` (layer 1, A4), and keeping the user's privacy setting |
| **The seed** | The runtime's local signing session (`local_session_secret`). Coinage runs only on the device that holds the seed (layer 1, section 6), so the runtime turns it on only with a local session |

## 2. Component catalogue

### Band V — Native surface
*Thin: a switch, one handle and one import. Nothing here is durable.*

---

#### V1 · Turning coinage on

**Owns** nothing. **Band:** thin surface.

```rust
// on HostRuntimeConfig
coinage_enabled: bool,

// on NativeTrUApiHostRuntime
async fn coinage() -> Result<Arc<NativeCoinage>, CoinageUnavailable>;

enum CoinageUnavailable {
    Off,                                      // `coinage_enabled` is false, no local session, or a stack without coinage
    UndecodableStore,                         // layer 1 StartError::UndecodableStore (G3 invariant 1)
    NotStarted { reason: String },            // any other StartError, with its message
}
```

- **Construction.** When `coinage_enabled` is set and the runtime has a local session, the runtime turns coinage on before it starts the core's services, so layer 1 and layer 2 start with them (layer 1, G3). Otherwise coinage stays off, and the layers serve no RFC-6 or RFC-17 call (layer 2, section 1). An app that ran a coinage engine of its own imports its wallet first (V3).
- **The registry contract.** It comes from the stack the core runs, and the app cannot set another one. A stack that names none has no registry: the wallet cannot be recovered from the seed alone, and `recoverable()` stays pending (layer 1, G3 invariant 4).
- **`coinage`** waits until layer 1's `start` has returned, then returns a handle on the running layer, or the reason it cannot. `CoinageUnavailable` belongs to the core's wiring of the layers, not to layer 1: it translates layer 1's `StartError` as the code block says, and adds `Off`. The start itself waits for the seed, which the local session supplies after the core's services have started. Every call returns a handle on the same layer, and after a failed start every call returns the same failure, until the app constructs the runtime again. The start does not wait for the chain, so coinage is on also when the app opens offline. A balance then shows from the last chain parameters that passed the check, and an operation waits until the runtime was checked in this run (layer 1, G3 `get_cached` and `get_latest`). An unsupported runtime does not end the start. It is the error `UnsupportedRuntime` of the calls that need the parameters.
- **Driving the layers.** Once layer 1 has started, the core follows the People chain's best heads for as long as the runtime lives. For each head it calls layer 1's `on_block` (F1) and then layer 2's `run_due` (layer 2, section 1), so the app does not call the entry point while the runtime runs. When the node's subscription ends, the core subscribes again after six seconds.

**Invariants**
1. **No call reaches layer 1 before it accepts operations.** `coinage` never returns a handle before G3's start sequence has finished (layer 1, G3 invariant 5).
2. **Coinage runs only where the seed is.** Without a local session there is no layer, and `coinage` answers `Off`.

---

#### V2 · The handle

**Owns** nothing. **Band:** thin surface.

`NativeCoinage` exposes the primitives the app's screens need, each on the main purse, and with layer 1's own types: the canonical types carry UniFFI derives, and no native mirror of them exists. Every operation the app starts has the key `OpKey { scope: "coinage/app", id }`, with `id` chosen by the app (invariant 1). Layer 2's scope and every product's scope are distinct from it (layer 2, section 1), so an app key never names a product's operation.

```rust
// ---- Reading ----
async fn balance() -> Result<Balance, Error>;                            // G1 query_purse(MAIN).balance
async fn observe_balance(observer: NativeBalanceObserver) -> Result<NativeSubscription, Error>;    // G2 balance(MAIN)
async fn observe_holdings(observer: NativeHoldingsObserver) -> Result<NativeSubscription, Error>;  // G2 holdings(MAIN)
async fn recoverable() -> Result<Recoverability, Error>;                 // G1
async fn observe_events(observer: NativeEventObserver) -> Result<NativeSubscription, Error>;       // G2 events()
async fn asset_unit() -> Result<u128, Error>;                            // G1

// ---- Paying and being paid ----
async fn export(id: [u8; 32], retry: Retry, amount: Amount, confirmed: bool) -> Result<Export, Error>;
fn commit_export(id: [u8; 32]) -> Result<(), Error>;                     // blocks; within: none (invariant 2)
async fn release_export(id: [u8; 32]) -> Result<(), Error>;
async fn reclaim(id: [u8; 32], export: [u8; 32]) -> Result<Started, Error>;  // into MAIN
async fn import(id: [u8; 32], retry: Retry, coins: Vec<CoinSecret>) -> Result<Started, Error>;  // into MAIN, UnusableCoins::Skip
async fn importing(coins: Vec<CoinSecret>) -> Result<bool, Error>;

// ---- Value in and out ----
async fn top_up(id: [u8; 32], retry: Retry, amount: Amount, funding: NativeFunding) -> Result<Started, Error>;
async fn offload(id: [u8; 32], retry: Retry, amount: Amount, to: AccountId, confirmed: bool) -> Result<Started, Error>;

// ---- Following and ending an operation ----
async fn observe_status(id: [u8; 32], observer: NativeStatusObserver) -> Result<NativeSubscription, Error>;
async fn observe_export_status(id: [u8; 32], observer: NativeExportStatusObserver) -> Result<NativeSubscription, Error>;
async fn completion(id: [u8; 32]) -> Result<Option<Completion>, Error>;
async fn cancel(id: [u8; 32]) -> Result<(), Error>;

// ---- Recovery and privacy ----
async fn reconstruct(id: [u8; 32], deep: bool) -> Result<Started, Error>;   // Purses::MainOnly, Retry::Never
async fn set_privacy(preset: PrivacyPreset, thresholds: Option<PrivacyThresholds>) -> Result<(), Error>;  // A4
fn observe_recovery(observer: NativeRecoveryObserver) -> NativeSubscription;   // the state of the first scan (layer 1, F4)

// ---- Implemented by the app ----
trait NativeBalanceObserver      { fn on_balance(balance: Balance); }
trait NativeHoldingsObserver     { fn on_holdings(holdings: Holdings); }
trait NativeStatusObserver       { fn on_status(item: StatusItem); }
trait NativeExportStatusObserver { fn on_export_status(coins: Vec<ExportedCoinStatus>); }
trait NativeEventObserver        { fn on_event(event: Event); }
trait NativeRecoveryObserver     { fn on_recovery(state: RecoveryState); }
trait NativeFunding              { fn account() -> AccountId; fn sign(payload: Vec<u8>) -> Option<Signature>; }  // G1 Funding

enum RecoveryState { NotNeeded, Scanning, Finished { found: Amount } }
```

- `Error` is layer 1's (G1), crossing UniFFI as a flat error named `CoinageError`: its variant and message. Each call does what its layer-1 primitive does, with these arguments fixed: the purse is the main purse, and `export` and `offload` pass `Initiator::User`, because the app's screens act only on the user's instruction. `import` passes `UnusableCoins::Skip`, so one bad key does not hold up the other coins of a received payment. `reclaim`'s `export` argument is the `id` the export was started under. It takes no retry policy: layer 1 gives each coin five minutes, counted from when the coin exists.
- Each `observe_*` call delivers what its G2 stream emits, in order, to the observer, until the app cancels the returned subscription or the stream closes (layer 1, G2). A subscription does not survive a restart of the runtime; the app subscribes again (layer 1, G2 invariant 5).
- A `NeedsConfirmation` answer means the spend needs value the user has not agreed to use (layer 1, A4). The app asks the user, and on agreement calls again with the same `id` and `confirmed: true`. A `NoUnloadToken` answer means that the free transfers of the day are used up, and the app says so (layer 1, D1 invariant 1).
- **`commit_export`** blocks until the commit is stored, unlike every other call, because an app calls it as the last action of the transaction that saves the payment message, and such a transaction cannot wait for an asynchronous call. When saving the message or sending the payment fails after the commit, the app calls `release_export` first. That answers `ExportClosed` for a committed export, and the app then calls `reclaim` with a new `id`.
- **`observe_recovery`** says how far the first scan after a reinstall is: not needed on a wallet that has no earlier installation, scanning, or finished with the value it found. The app cannot follow the scan by `observe_status`, because the core starts it and the app has no key for it.
- **`set_privacy`** stores the policy of the preset the user chose (layer 1, A4 `preset_policy`, G1 `set_policy`); every preset passes A4's check. `thresholds` are the readiness values from the app's remote configuration, and without them the preset uses the ones the core ships. Layer 1 keeps the stored policy across restarts, and the core starts a fresh store with *Fastest* (layer 1, A4). The app keeps the user's setting itself, and calls `set_privacy` whenever the user or the remote configuration changes it and after each start, so a fresh store gets the user's setting too.

**Invariants.** These are the rules an app follows; the core relies on them and cannot check them.
1. **An id names one operation.** A call whose `id` names an operation with the same arguments joins it, and one with other arguments is refused with `KeyReused` (layer 1, B4). So the app derives each id from something it has made durable before the call, such as the id of the chat message a payment travels in, and the same call after a crash or a second delivery joins the first instead of starting another. A new attempt that must not join an ended one, such as a second reclaim of one export after the first ended, needs a new id.
2. **An export is committed before its secrets become durable anywhere.** The app keeps its messages in its own store, so it cannot pass a store transaction to `commit_export`, and it follows layer 1's ordering rule instead: commit no later than the moment it makes the secrets durable anywhere else (layer 1, G1 invariant 3). The other order is the only one that loses money. A payment the user abandons before the commit is released with `release_export`.
3. **After a crash, every export that was not committed ends.** It is released at the next start (layer 1, G3 invariant 5), and `completion` reports `Failed(NotCommitted)`. A crash after the commit is not covered. When the app dies between the commit and the end of the transaction that saves the message, or before it sends a merchant's message, the amount has left the balance and no screen shows it. The core keeps no list of open exports for the app. The coins stay on chain, and a reconstruction after a reinstall finds them (layer 1, P1). When the app does learn that a committed payment was not delivered, it takes the coins back with `reclaim`. The user can also reclaim a payment that was sent but not claimed; whichever side moves a coin first owns it (layer 1, C1 invariant 4).
4. **A payment received is claimed under an id derived from the payment**, with `Retry::Until` its claim deadline, so a second delivery of the same message joins the first claim. A received payment in an imported wallet (V3) keeps the id the app claims it under, so a later call joins the imported claim.
5. **The app holds a coin secret only while it handles it**: an export's secrets go into the payment message, and a received message's secrets go to `import`. Neither is logged.
6. **The app keeps the runtime running in the background** as it does for the durability engine's open work, so the layers keep observing the chain and running what is due (layer 1, F2 invariant 2).

---

#### V3 · The import

**Owns** nothing: layer 1's B2 keeps the rows and the record of the import. **Band:** thin surface.

The import copies the wallet of the coinage engine an app shipped with into the core, once, with everything it knew.

```rust
fn import_coinage(directory: String, wallet: AppCoinage) -> Result<ImportOutcome, CoinageImportError>;   // blocks
fn top_up_key_name(product: String, id: [u8; 32]) -> Vec<u8>;

enum ImportOutcome {
    Imported,
    AlreadyInUse,     // this wallet was imported before and coinage has started; nothing changed
}

struct AppCoinage {
    current: AppInstallation,
    earlier: Vec<AppInstallation>,
    registered_in: Option<[u8; 20]>,      // the contract that lists the current installation
    coins: Vec<AppCoin>,
    vouchers: Vec<AppVoucher>,            // recycler entries, as both apps name them
    transactions: Vec<AppTransaction>,    // finished ones too, in the order of their ids
    sent_payments: Vec<AppSentPayment>,
    received_payments: Vec<AppReceivedPayment>,
    external_payments: Vec<AppExternalPayment>,
    top_ups: Vec<AppTopUp>,
    privacy: PrivacyPreset,
}
```

- **`import_coinage`** opens the core database in `directory` and writes the whole wallet in one store transaction (layer 1, B2). It needs no runtime, no session and no callback, so the app calls it from its own database migration, before it constructs the runtime. It writes nothing when a row names an asset the wallet does not carry, or when two transactions that have not failed consume one asset. The app leaves nothing out because it looks settled: the core needs a spent coin's transaction to know that the coin is spent. It passes the next index of coins and of vouchers as numbers of their own (layer 1, B2).
- **`top_up_key_name`** gives the name under which the host's encrypted storage keeps the key that pays for a product's top-up. The import cannot reach that storage, so the app writes the key of an unfinished top-up there itself, under this name, before it calls `import_coinage`.

The app moves its wallet in this order:

1. The app's database migration reads the old coinage tables and calls `import_coinage`.
2. When the import succeeds, the migration commits the app's new schema version. When it fails, the migration rolls back and the app stops. A failed import is a bug, and an app that went on without its wallet would show the user an empty one. The next launch tries again.
3. The app constructs the runtime with `coinage_enabled`, and never starts its own engine again.

The two databases cannot commit together. The core commits first. If the app does not commit after that, the next launch imports again: the second import replaces the first while coinage has not started, and answers `AlreadyInUse` once it has.

**Invariants**
1. **The import runs before the runtime starts coinage.** After the first start an import is an error, unless the same wallet was imported before (layer 1, G3 invariant 8).
2. **An app does not go on without the import.** It neither turns coinage on nor runs its old engine after a failed import. The app's schema version goes up in the same release, so an older app version, which would allocate from counters that are behind, cannot open the wallet.

## 3. Open decisions

None.
