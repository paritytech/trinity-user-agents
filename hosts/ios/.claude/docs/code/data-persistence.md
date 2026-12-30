# Data Persistence

## Overview

Three persistence layers: CoreData (primary), UserDefaults (preferences), and iCloud (sync).

## Data of each Trinity stack

The app runs one Trinity stack per launch. It is the build's own, unless the person picked an imported one. A Release
build always runs its own. `TrUAPIBundledStack` reads the pick from `SettingsManager.shared`. The seed, the
Remote Config overrides, the coin privacy choice (`CoinageRecyclingStrategyStore`) and the settings of the app or the
device are the same on every stack.
Everything else belongs to one stack, and `StackStorage` (`Common/Storage/`) decides where that stack keeps it:

- The bundled stack has no storage name and uses the plain paths and keys. Never change them, installed apps have their
  data there.
- Any other stack's files go under `Stacks/<name>/` in the same container, and its keys start with `<name>.`.
- The name is the core's `BundledStack.storageName()`. Never tell stacks apart by their chains, a fork has the same
  genesis hashes as its source.

| New store | How it stays on its stack |
|---|---|
| Setting | `StackSettingsManager.shared` |
| File or database | `StackStorage.current.directory(in:)` for the container |
| App group value, Keychain item or image cache key | `StackStorage.current.key(_:)`, unless the key is a URL, or already holds a content hash or an id that is random on each stack |
| Web view with product pages | `StackStorage.current.websiteDataStore` |
| Notification identifier with no random part | `StackStorage.current.key(_:)` |

`SettingsManager.shared` is for the shared settings only.

The stores the app gives the core (`TrUAPILocalStorage`, `TrUAPIEncryptedStorage`) are the same on every stack. The core
puts an imported stack's name before its keys itself, except the key of the Remote Config overrides. The app picks only
the core's database directory.

The app writes the running stack's name to the app group at launch, before it opens a store, and the notification
extension opens the same stack's stores. The system can keep the extension's process through an app relaunch. When the
name has changed since that process started, the extension shows the generic message and leaves the database alone.

When the app changes stacks, `StackReminderCanceller` cancels every alarm and notification. The old stack keeps its
reminders in its own settings and database, and `ProductGameReminderCenter` and `ProductNotificationScheduler` set them
again once the app is back on it, except those whose time has passed. Code that adds another kind of reminder has to do
the same, or a stack change loses it.

## CoreData

### Two Separate Models

1. **SubstrateDataStorageFacade** — blockchain data (chains, assets, balances, accounts)
   - Model: `SubstrateDataModel.xcdatamodeld`
   - For chain metadata, asset registries, account data

2. **UserDataStorageFacade** — user data (contacts, preferences, identity)
   - Model: `UserDataModel.xcdatamodeld` (31 version migrations!)
   - For user-specific data, chat, settings

### Repository Pattern

```swift
// CoreDataRepository<T, U> with CoreDataCodable protocol
// T = CoreData NSManagedObject subclass
// U = domain model

let repository = CoreDataRepository<CDModel, DomainModel>(
    storageFacade: SubstrateDataStorageFacade.shared,
    mapper: AnyCoreDataMapper(mapper)
)
```

### Mapper Pattern (Critical)

**When modifying part of an existing entity, create a separate mapper instead of fetch-modify-save.**

```swift
// GOOD: Separate mapper for partial updates — prevents race conditions
class PartialEntityMapper: CoreDataMapperProtocol {
    func apply(changes: PartialUpdate, to entity: CDEntity) {
        entity.specificField = changes.value
    }
}

// BAD: Fetch-modify-save — race condition prone
let entity = try fetch(id)
entity.field = newValue
try save(entity)
```

This is documented in CLAUDE.md and enforced in reviews.

### Concurrency modes

`CoreDataService` (Operation-iOS 3.0.0) takes a `concurrencyMode`. `CoreDataConcurrencyPolicy` names both
modes — `.app` is `.concurrent(readerConcurrency: 2)` (writer + observer + short-lived readers), and
`.notificationServiceExtension` is `.serial` (one context, 2.x behaviour) — and `forCurrentTarget` picks
between them **at compile time**: the extension declares `NOTIFICATION_SERVICE_EXTENSION` in
`NotificationServiceExtension/Configs/*.xcconfig`, the app declares nothing. A new target that links these
files must declare its own mode there; nothing is inferred from the running bundle. Rollback is one line in
that file.

| Entry point | Use for | Contract |
|---|---|---|
| `performWrite` | any mutation | one transaction: the service saves when the block leaves changes and rolls back on throw. **Never call `save()` / `rollback()` inside.** |
| `performRead` | one-shot fetches | runs on a reader context that may overlap the writer; never mutate |
| `performObserve` | fetched results controllers, long-lived observers | the observer context; merges every writer save automatically, never reset |
| `perform` (StructuredConcurrency) | legacy | writer context, caller saves; no call sites should remain |

Contracts worth knowing (Operation-iOS 3.0.0):

- A `performRead` block that mutates fails with `CoreDataServiceError.readLeftChanges`; it is not silently
  discarded. Return plain values only — in concurrent mode the reader context is gone when the completion runs.
- `close()` drains in-flight work; anything arriving while it drains is rejected with `closeInProgress`, and
  a `drop()` during the drain throws the same. A read's completion may close the service, a read's block may not.
- The configuration takes a `logger` (both facades pass `Logger.shared`). It surfaces diagnostics that cannot
  be raised as errors, such as a row the mapper could not read or a remote delete with no tombstone.
- Cross-process deletes reach `CoreDataContextObservable` only if the entity's identifier attribute is marked
  **Preserve After Deletion** in the model. No entity sets it today; the extension only inserts, so nothing is
  lost. Mark it in the same version bump if the extension ever starts deleting rows.

Repositories already route fetches to readers and saves to the writer; `subscribeSnapshot` attaches to the
observer. Raw-context code goes through the async `performWrite` / `performRead` bridges in
`StructuredConcurrency`. See the library README section "Core Data concurrency modes".

`subscribeSnapshot` re-maps only the rows its fetched results controller reports as inserted, updated, moved
or deleted (mapped models are cached by object ID), so mapper cost is per change, not per subscriber × rows.
A row whose *related* objects change without the row itself changing is not re-mapped; derived-state
subscribers (coin and voucher state from `CDDurableTx`) get their refresh because the durable-tx repository
touches the parent rows (`CoinageTxRowObserver`); `TransferStateCoreDataStore` does the same for the
chat message when its transfer state row changes. Do the same for any new relationship-derived mapper.

### Migration

- `Common/Storage/Migration/` — migration strategies
- UserDataModel is versioned — always add a new version for schema changes
- Test migrations thoroughly

#### Adding a UserDataModel version (all four steps, same PR)

Missing any of these compiles fine but breaks migration at runtime (step 4 has been missed more than
once — the schema shipped while the facade still loaded the previous model):

1. Copy the latest `UserDataModel{N}.xcdatamodel` to `UserDataModel{N+1}.xcdatamodel` inside
   `UserDataModel.xcdatamodeld` and apply the schema change there; update `.xccurrentversion`.
2. Add `case version{N+1} = "UserDataModel{N+1}"` to `UserStorageVersion`.
3. Chain it in `UserStorageVersion.nextVersion()` (`version{N} → version{N+1}`, new case → nil).
4. Switch `UserStorageParams.modelVersion` to `.version{N+1}` in `UserDataStorageFacade.swift`.

Lightweight migration (automatic + inferred mapping) covers additive changes; new non-optional
attributes need a `defaultValueString`. If lightweight isn't possible, add an
`NSEntityMigrationPolicy` (see the doc comment on `UserStorageParams`).

## UserDefaults

- **Use `StackSettingsManager`**, or `SettingsManager` for a setting every stack shares, instead of direct
  UserDefaults access
- Located in `Common/UserDefaults/`
- For session data and user preferences
- The **App Group suite** (`SharedContainerGroup.userDefaults`) holds the ids that index the Keychain:
  `SettingsKey.installationKeyId` (raw key `io.polkadot.app.entropy.id.v3`;
  `InstallationKeyIdStore`), `deviceEncryptId`, and the product resource store id. A missing App Group
  entitlement must trap, never onboard into an empty suite.

## Device backup

What an iOS device backup carries, and what the app does about it:

- **Backed up**: standard UserDefaults, the App Group suite, each stack's `io.products.dotns.cache` suite,
  Documents and Application Support files (except the chat attachments directory).
- **Not backed up**: each stack's CoreData directory. Operation-iOS `CoreDataService` creates it with
  `isExcludedFromBackup` (`CoreDataPersistentSettings.excludeFromiCloudBackup` defaults to `true`; both
  facades keep the default). Nothing else may create that directory first, or the flag is never set.
- **Relied upon by coinage**: the current installation is a row in that directory (`CDCurrentInstallation`),
  so a same-device restore — Keychain back, database gone — starts a new installation and recovers the old
  one through the contract, instead of keeping Keychain counters for a subtree whose coins were lost
  (see architecture/coinage.md, Installations).
- **Not restored onto another device**: every app-side Keychain item (`Keychain()` is
  `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`). The iCloud mnemonic backup is a separate,
  synchronizable item and is the recovery path.
- `RestoredBackupGuard` runs first in the serial launch chain built by `RootPresenterFactory`: when the
  installation key id is present but `hasRootEntropy()` is false — a backup restored onto another
  device — it calls `LocalStateEraser.eraseUserState()`, which removes only the previous wallet's identity
  (`username`, `usernameClaimed`) and its progress (`backendSessionId`, `nextSyncUpdateId`, the device
  transfer checkpoint) from the
  standard suite, for every stack. Nothing
  else is touched: the wallet gate already routes such a launch to onboarding or iCloud recovery, wallet
  creation writes a new key id, the CoreData directory was never in the backup, `deviceEncryptId` and the
  product resource store id index Keychain items that self-heal, and preferences belong to the device. A
  Keychain read error propagates and erases nothing. The TESTNET factory reset wipes every suite, the
  Keychain, both (open) stores, and every stack's files and web storage on its own. The running stack's core database and
  runtime cache stay, because the process still uses them. Add a new store's directory to `StackDataEraser`.
- `LegacyOnrampStateCleanup` runs on every launch from `AppDelegate` and removes the on-ramp ids the removed
  Meld integration left (`fiatOnrampSessionIds`, `fiatOnrampTrackedTransactionIds`), so upgraded installs
  drop them too.

## iCloud

- **CloudBackup module** for data synchronization
- `coinageBackupSyncService` in ServiceCoordinator for coinage sync
- Located in `Inherited/CloudBackup/` (legacy) and `Common/Cloud/`

## Lazy Repository Creation

When a service may need different repository types at different times, store the `StorageFacadeProtocol` reference and create repositories on demand:

```swift
// GOOD: Store facade, create repos lazily
class SomeService {
    private let storageFacade: StorageFacadeProtocol

    init(storageFacade: StorageFacadeProtocol) {
        self.storageFacade = storageFacade
    }

    func fetchItems() {
        let repo = storageFacade.createRepository(/* specific config */)
    }
}

// BAD: Eagerly create single repo in init
class SomeService {
    private let repository: CoreDataRepository<CDItem, Item>  // Locked to one type
}
```

(review: "store facade to create different repositories depending on the case")

## Hard Rules

1. **Separate mappers for partial updates** — prevents race conditions
2. **Use `StackSettingsManager`** (or `SettingsManager` for a shared setting), not direct UserDefaults
3. **New CoreData version for schema changes** — never modify existing versions
4. **Repository pattern for all data access** — `CoreDataRepository<T, U>` with typed mappers
5. **Feature-specific entity naming** — prefix entity names with feature context
6. **Store facade for lazy repos** — when multiple repository types needed, store facade and create on demand

## Seams

| Seam                       | Where                                    | When to touch                        |
|----------------------------|------------------------------------------|--------------------------------------|
| Substrate storage facade   | `Common/Storage/SubstrateDataStorageFacade` | Blockchain data schema changes    |
| User storage facade        | `Common/Storage/UserDataStorageFacade`   | User data schema changes             |
| CoreData models            | `*.xcdatamodeld`                         | Entity/attribute changes             |
| Migration strategies       | `Common/Storage/Migration/`              | Schema migration logic               |
| Settings manager           | `Common/UserDefaults/`                   | Adding new preference keys           |
