# Dependency Injection & Services

## Overview

No DI framework (unlike Android's Hilt). Dependencies are wired manually via:
- **ServiceCoordinator** — central service orchestrator
- **DependencyLocator** — service location pattern
- **Wireframe** factories — VIPER module assembly

## ServiceCoordinator

`polkadot-app/Common/Services/ServiceCoordinator.swift`

Central hub managing the app's long-lived services. Created in MainTabBar module and passed to child modules as needed.

### Managed Services
- `balancesUpdatingService` — asset balance syncing
- `chatCoordinator`, `callCoordinator` — messaging & calls
- `signInHostCoordinator` — authentication
- `attachmentUploadService`, `attachmentDownloadService` — file handling
- `depositService` — deposit operations
- `polkadotHandshakeService` — protocol handshake
- `coinageService`, `coinageBackupSyncService` — digital identity
- `audioSessionManager` — audio management
- `determineStateSyncService` — state synchronization
- `accountManager` — product account management
- `allowanceManagerFacade` — transaction allowances

### The Core outlives the coordinator

`ServiceCoordinator` lives for one Dashboard session: from the start of the dashboard's services until they all
stop. The TrUAPI core lives for the whole app process. `DashboardServices.coreModuleProvider` assembles one
`CoreModule` on first ask and hands it to every coordinator through `ServiceCoordinatorFactory`. The module holds
the runtime provider and what must live as long as the core: coinage, the durable transaction engine, the
allowance managers, the worker engine, the per-product worker contexts, the router for the core's own prompts,
the stack notices, the game reminders and `FundingService`.

- Coinage needs a wallet, so `coreModule()` returns `nil` without one (or without the chain or keys). `nil` is not
  cached.
- `RootInteractor` starts the core through `CoreStarting` when it decides on the dashboard, and for no other
  destination: the core is told this phone is active, and would recover NFTs on one that is not.
- `createDefault` calls `core.start()` too, because a background launch never reaches the root. Starting twice is
  harmless.
- The coordinator sets coinage up and starts the engine, and `stopAll()` stops the engine and throttles coinage
  through `core.throttleCoinage`. The next setup awaits that throttle, so a late one cannot undo it. The core keeps
  calling while coinage is throttled: payments that need the denomination context wait for the next setup, and
  nothing may write coin rows meanwhile (a device transfer reads them).
- `stopInteractive()` and `stopAll()` dismiss the funding screens: the tab bar that read their events is gone.
- A factory reset keeps the process, so it calls `coreModuleProvider.dropCore()` once the services stopped and
  before it erases anything. That shuts the runtime down, releases the module and removes the core database. The
  next ask assembles a new one. Whatever else holds the runtime (`RootDependencyLocator`,
  `CoreDurableRecoveryTask`) must be let go there.
- Never capture a session's service in an object of the module.
- Ask for the module only after launch readiness. It reads the chains and the bundled stack's services.

## Module Assembly (Wireframe)

Each VIPER module is assembled in its Wireframe:
```swift
static func createModule(/* dependencies */) -> UIViewController {
    let view = SomeViewController()
    let presenter = SomePresenter()
    let interactor = SomeInteractor(dependency: dependency)
    let wireframe = SomeWireframe()

    view.presenter = presenter
    presenter.view = view
    presenter.interactor = interactor
    presenter.wireframe = wireframe
    interactor.presenter = presenter

    return view
}
```

## Service Lifecycle Protocol

All managed services follow `ApplicationServiceProtocol`:

```swift
protocol ApplicationServiceProtocol {
    func setup()     // Initialize and start
    func throttle()  // Reduce activity (backgrounding)
}

protocol AsyncApplicationServicing {
    func setup() async
    func throttle() async
}
```

Services are set up on app launch via ServiceCoordinator, throttled when backgrounding.

## Hard Rules

1. **Services must be non-optional in coordinators** — if always expected, declare as non-optional. "I think we need always assume that service should be created successfully and pass non nil to coordinator in init." (PR review)
2. **No init{} side effects** — services should be passive until explicitly started
3. **Don't block users during startup** — separate async setup from required initialization
4. **Single responsibility per service** — don't inject unrelated concerns into existing services
5. **Use existing protocol abstractions for system services** — e.g., `UserNotificationServicing` instead of direct `UNUserNotificationCenter`
6. **Don't expose internal sub-services through protocol properties** — wire them internally during setup
7. **Don't create unnecessary provider/wrapper classes** — when the service can be configured directly
8. **Collapse single-purpose factories into services** — when a factory just wraps a network fetch and the service just calls it through, merge them
9. **Inject logger through init** — not via `Logger.shared` singleton inside methods
10. **Store StorageFacade reference for lazy repositories** — when a service may need different repository types at different times, store the facade and create repositories on demand rather than eagerly in init
11. **Prefer a protocol over a closure for injected dependencies** — model a collaborator as a named protocol with an implementation (e.g. `DateProviding` / `NowDateProvider`) rather than passing a bare `() -> T` closure. The protocol names the role, is discoverable and reusable, gives mocks a clear conformance point, and can grow additional methods without changing every call site. Reserve closures for genuinely one-off, single-call callbacks.

## App Initialization Flow

1. `AppDelegate.didFinishLaunching` — issue monitoring, background tasks, push registration, analytics
2. `SceneDelegate.scene(_:willConnectTo:)` — RootWindow, ThemeManager, TypographyManager, RootPresenter
3. `RootInteractor.setup()` — determines app state (onboarding, restore, dashboard, broken, jailbroken) and starts the core for the dashboard
4. `MainTabBar` — initializes ServiceCoordinator, starts service subscriptions

### Build Configuration Guards
- Sentry must not run in unit tests or preview builds
- Guard with environment checks in `AppDelegate` initialization
- Build scripts excluded for Debug configuration
- Build phase scripts for symbol upload (Sentry dSYMs) must exclude Debug

## Seams

| Seam                     | Where                                    | When to touch                           |
|--------------------------|------------------------------------------|-----------------------------------------|
| ServiceCoordinator       | `Common/Services/ServiceCoordinator.swift` | Adding/removing managed services       |
| Wireframe factories      | `Modules/{Name}/{Name}Wireframe.swift`   | Module dependency changes               |
| DependencyLocator        | `Common/Services/DependencyLocator.swift`| Service location changes                |
| App startup              | `AppDelegate.swift`, `SceneDelegate.swift`| Initialization order changes           |
