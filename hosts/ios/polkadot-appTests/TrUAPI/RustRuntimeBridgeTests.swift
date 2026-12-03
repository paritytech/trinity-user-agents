import Foundation
import Testing
import DesignSystem
import ChainRegistry
import Products
import SubstrateSdk
import Keystore_iOS
import StructuredConcurrency
import TrUAPIHost

// Scoped import: the TrUAPIHost module also declares a *type* named TrUAPIHost,
// so `TrUAPIHost.ProductAccountId` cannot disambiguate from Products'.
import struct TrUAPIHost.ProductAccountId
import UIKitExt
import StructuredConcurrencyTestSupport
@testable import polkadot_app

// MARK: - Helpers

private let testProduct = ProductExecutionConfig(productId: try! ProductId("test.product.dot"), executionKind: .app)

private func makeRegistryPool(chainRegistry: ChainRegistryProtocol) -> TrUAPIV2SpecConnectionPool {
    TrUAPIV2SpecConnectionPool(
        chainRegistry: chainRegistry,
        applicationHandler: MockApplicationHandler(),
        dateProvider: MockDateProvider(),
        logger: Logger.shared
    )
}

private func makeTestDefaults() -> UserDefaults {
    UserDefaults(suiteName: "io.polkadotapp.tests.truapi-bridge") ?? .standard
}

// MARK: - Stubs

private struct StubHostProvider: ProductHostProviding {
    func host(rawString _: String) -> ProductHost? {
        nil
    }

    func host(url _: URL) -> ProductHost? {
        nil
    }

    func host(navigationDestination _: String) -> ProductHost? {
        nil
    }

    func page(url _: URL) -> ProductPage? {
        nil
    }

    func page(navigationDestination _: String) -> ProductPage? {
        nil
    }

    func host(label _: String) -> ProductHost? {
        nil
    }

    func resolveHost(label _: String) async throws -> ProductHost? {
        nil
    }

    func resolveHost(rawString _: String) async throws -> ProductHost? {
        nil
    }
}

// MARK: - Bridge factory

@MainActor
private func makeBridge(
    productId: ProductId = try! ProductId("test.product.dot"),
    permissionGuard: MockPermissionGuard = MockPermissionGuard(),
    osPermissionAsker: MockOSPermissionAsker = MockOSPermissionAsker(),
    notificationScheduler: MockNotificationScheduler = MockNotificationScheduler(),
    gameReminders: MockGameReminderScheduler? = nil,
    reminderPermissionAsker: MockReminderPermissionAsker = MockReminderPermissionAsker(),
    chainRegistry: MockChainRegistry = MockChainRegistry(),
    confirmationPresenter: MockConfirmationPresenter = MockConfirmationPresenter(),
    preimageCache: TrUAPIPreimageCache = TrUAPIPreimageCache { _ in nil },
    productStorageFails: Bool = false,
    hostProvider: ProductHostProviding = StubHostProvider(),
    themeManager: MockThemeManager = MockThemeManager(),
    card: (any ExpandedCardCovering)? = nil,
    router: MockNavigationRouter? = nil
) -> RustProductExecutionBridge {
    let router = router ?? MockNavigationRouter()
    let pool = makeRegistryPool(chainRegistry: chainRegistry)
    let productStorage: TrUAPILocalStoring = productStorageFails
        ? FailingProductStorage()
        : TrUAPILocalStorage.createProductLocalStorage(
            productId: productId,
            defaults: makeTestDefaults()
        )
    return RustProductExecutionBridge(dependencies: .init(
        productId: productId,
        permissionGuard: permissionGuard,
        osPermissionAsker: osPermissionAsker,
        notificationScheduler: notificationScheduler,
        gameReminders: gameReminders ?? MockGameReminderScheduler(),
        reminderPermissionAsker: reminderPermissionAsker,
        navigationRouter: router,
        chainRegistry: chainRegistry,
        chainConnections: pool,
        productStorage: productStorage,
        coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: makeTestDefaults()),
        confirmationPresenter: confirmationPresenter,
        preimageCache: preimageCache,
        hostProvider: hostProvider,
        themeManager: themeManager,
        logger: Logger.shared
    ), card: card)
}

// MARK: - Tests

/// MainActor suite: MockNavigationRouter is @MainActor, and Swift Testing
/// does not run tests on the main thread by default.
@MainActor
struct RustRuntimeBridgeTests {
    // MARK: navigateTo

    /// The core hands over a Pocket link as `polkadotapp://pocket/...`, which names
    /// no product. Opened as a product page it would go nowhere, so it has to
    /// reach the router's app-link path, which takes it to the Pocket.
    @Test func navigateToHandsAPocketLinkToTheAppLinkPath() async throws {
        let router = MockNavigationRouter()
        let bridge = makeBridge(
            hostProvider: ProductHostFactory(tldProvider: StubDotNsTldProvider(tld: "dot")),
            router: router
        )
        let link = "polkadotapp://pocket/add?product=game.dot&card=loyalty"

        try await bridge.navigateTo(url: link)

        #expect(router.navigatedPage == nil)
        #expect(router.openedURL == URL(string: link))
    }

    /// A player who refused notifications can only turn them back on in the
    /// system settings, so the link has to reach them rather than the app-link
    /// path, which knows no settings route.
    @Test func navigateToOpensTheNotificationSettings() async throws {
        let router = MockNavigationRouter()
        let bridge = makeBridge(router: router)

        try await bridge.navigateTo(url: "polkadotapp://settings/notifications")

        #expect(router.openedNotificationSettings)
        #expect(router.openedURL == nil)
        #expect(router.navigatedPage == nil)
    }

    /// The core answers the product with what the host throws, so a settings
    /// page that did not open has to come back as a navigation error.
    @Test func navigateToReportsNotificationSettingsThatDidNotOpen() async {
        let router = MockNavigationRouter()
        router.errorToThrow = ProductNativeApiError.navigationForbidden
        let bridge = makeBridge(router: router)

        await #expect(throws: HostNavigateToError.self) {
            try await bridge.navigateTo(url: "polkadotapp://settings/notifications")
        }
    }

    // MARK: devicePermission

    /// `devicePermission(.camera)` routes to
    /// `permissionGuard.requestDevicePermissionDecision(productId:capability:.camera)`
    /// and returns its verdict (async callback — awaited directly).
    @Test func devicePermissionRoutesToGuard() async throws {
        let guard_ = MockPermissionGuard()
        guard_.verdictToReturn = true
        let bridge = makeBridge(productId: try! ProductId("cam.product.dot"), permissionGuard: guard_)

        let result = try await bridge.devicePermission(product: testProduct, request: .camera)

        #expect(result == .allowAlways)
        #expect(guard_.requestedProductId == (try! ProductId("cam.product.dot")))
        #expect(guard_.requestedPermission == .deviceCapability(.camera))
    }

    @Test func devicePermissionDenied() async throws {
        let guard_ = MockPermissionGuard()
        guard_.verdictToReturn = false
        let bridge = makeBridge(permissionGuard: guard_)

        let result = try await bridge.devicePermission(product: testProduct, request: .notifications)

        #expect(result == .deny)
        #expect(guard_.requestedPermission == .deviceCapability(.notifications))
    }

    @Test func devicePermissionStatusReadsOSWithoutPrompting() async throws {
        for request in [HostDevicePermissionRequest.camera, .microphone, .notifications] {
            for status in [OSPermissionStatus.allowed, .denied, .notDetermined] {
                let osAsker = MockOSPermissionAsker()
                osAsker.statusToReturn = status
                let guard_ = MockPermissionGuard()
                let bridge = makeBridge(permissionGuard: guard_, osPermissionAsker: osAsker)
                let expected: DevicePermissionStatus =
                    switch status {
                    case .allowed: .granted
                    case .denied: .denied
                    case .notDetermined: .notDetermined
                    }

                #expect(try await bridge.devicePermissionStatus(request: request) == expected)
                #expect(osAsker.checkedCapabilities == [request.deviceCapabilityType])
                #expect(osAsker.requestedCapabilities.isEmpty)
                #expect(guard_.requestedPermission == nil)
            }
        }
    }

    @Test(arguments: [
        (HostDevicePermissionRequest.openUrl, DevicePermissionStatus.notApplicable),
        (.bluetooth, .notApplicable),
        (.nfc, .notApplicable),
        (.location, .notDetermined),
        (.clipboard, .notApplicable),
        (.biometrics, .notApplicable),
        (.motion, .notApplicable),
    ])
    func devicePermissionStatusWithoutOSQuery(
        request: HostDevicePermissionRequest,
        expected: DevicePermissionStatus
    ) async throws {
        let osAsker = MockOSPermissionAsker()
        let bridge = makeBridge(osPermissionAsker: osAsker)

        #expect(try await bridge.devicePermissionStatus(request: request) == expected)
        #expect(osAsker.checkedCapabilities.isEmpty)
        #expect(osAsker.requestedCapabilities.isEmpty)
    }

    // MARK: gameReminders

    @Test func scheduleReminderRingsAnAlarmAndAddsTheGameToTheCalendar() async throws {
        let gameReminders = MockGameReminderScheduler()
        let asker = MockReminderPermissionAsker()
        asker.alarmAllowed = true
        let bridge = try makeBridge(
            productId: ProductId("game.dot"),
            gameReminders: gameReminders,
            reminderPermissionAsker: asker
        )

        let reply = try await bridge.scheduleReminder(startsAt: 2_000_000_000_000)

        #expect(reply == HostRemindNextGameResponse(alarm: .granted, notifications: .notAsked, calendar: .granted))
        #expect(asker.asked == [.alarm, .calendar])
        #expect(try gameReminders.scheduled == [gameReminderCall(ringAlarm: true)])
    }

    /// Below iOS 26.1 there is no alarm, so notifications deliver the reminder.
    @Test func scheduleReminderWithoutAnAlarmNotifiesAndAddsTheGameToTheCalendar() async throws {
        let gameReminders = MockGameReminderScheduler()
        let asker = MockReminderPermissionAsker()
        asker.alarmAvailable = false
        asker.notificationsAllowed = true
        let bridge = try makeBridge(
            productId: ProductId("game.dot"),
            gameReminders: gameReminders,
            reminderPermissionAsker: asker
        )

        let reply = try await bridge.scheduleReminder(startsAt: 2_000_000_000_000)

        #expect(reply == HostRemindNextGameResponse(alarm: .notAsked, notifications: .granted, calendar: .granted))
        #expect(asker.asked == [.notifications, .calendar])
        #expect(try gameReminders.scheduled == [gameReminderCall(ringAlarm: false)])
    }

    @Test func scheduleReminderRejectsWhenCalendarAccessIsRefused() async throws {
        let gameReminders = MockGameReminderScheduler()
        let asker = MockReminderPermissionAsker()
        asker.alarmAllowed = true
        asker.calendarAllowed = false
        let bridge = try makeBridge(
            productId: ProductId("game.dot"),
            gameReminders: gameReminders,
            reminderPermissionAsker: asker
        )

        let reason = await rejectionReason { _ = try await bridge.scheduleReminder(startsAt: 2_000_000_000_000) }

        #expect(reason == "calendar access is turned off")
        #expect(asker.asked == [.alarm, .calendar])
        #expect(gameReminders.scheduled.isEmpty)
        #expect(try gameReminders.refused == [gameReminderRefusal(.calendarRefused)])
        #expect(gameReminders.cancelled.isEmpty)
    }

    /// From iOS 26.1 the alarm is required: notifications are not a fallback.
    @Test func scheduleReminderRejectsARefusedAlarmWithoutAskingAnythingElse() async throws {
        let gameReminders = MockGameReminderScheduler()
        let asker = MockReminderPermissionAsker()
        asker.alarmAllowed = false
        asker.notificationsAllowed = true
        let bridge = try makeBridge(
            productId: ProductId("game.dot"),
            gameReminders: gameReminders,
            reminderPermissionAsker: asker
        )

        let reason = await rejectionReason { _ = try await bridge.scheduleReminder(startsAt: 2_000_000_000_000) }

        #expect(reason == "alarms are turned off")
        #expect(asker.asked == [.alarm])
        #expect(gameReminders.scheduled.isEmpty)
        #expect(try gameReminders.refused == [gameReminderRefusal(.alarmsRefused)])
        #expect(gameReminders.cancelled.isEmpty)
    }

    @Test func scheduleReminderWithoutAnAlarmRejectsRefusedNotificationsWithoutAskingTheCalendar() async throws {
        let gameReminders = MockGameReminderScheduler()
        let asker = MockReminderPermissionAsker()
        asker.alarmAvailable = false
        asker.notificationsAllowed = false
        let bridge = try makeBridge(
            productId: ProductId("game.dot"),
            gameReminders: gameReminders,
            reminderPermissionAsker: asker
        )

        let reason = await rejectionReason { _ = try await bridge.scheduleReminder(startsAt: 2_000_000_000_000) }

        #expect(reason == "notifications are not allowed")
        #expect(asker.asked == [.notifications])
        #expect(gameReminders.scheduled.isEmpty)
        #expect(try gameReminders.refused == [gameReminderRefusal(.notificationsRefused)])
        #expect(gameReminders.cancelled.isEmpty)
    }

    // MARK: remotePermission

    /// `remotePermission`: Remote{domains:["a.io"]} maps to
    /// `ProductPermission.networkAccess(domain: "a.io")` batched request.
    @Test(arguments: [Products.PermissionDecision.allowOnce, .allowAlways, .deny])
    func remotePermissionDomains(decision: Products.PermissionDecision) async throws {
        let guard_ = MockPermissionGuard()
        guard_.decisionToReturn = decision
        let bridge = makeBridge(permissionGuard: guard_)

        let result = try await bridge.remotePermission(product: testProduct, request: .remote(domains: ["a.io"]))

        let expected: TrUAPIPermissionDecision =
            switch decision {
            case .allowOnce: .allowOnce
            case .allowAlways: .allowAlways
            case .deny: .deny
            }
        #expect(result == expected)
        #expect(guard_.requestedBatchedPermissions == [.networkAccess(domain: "a.io")])
    }

    @Test func remotePermissionWebRTC() async throws {
        let guard_ = MockPermissionGuard()
        let bridge = makeBridge(permissionGuard: guard_)

        let result = try await bridge.remotePermission(product: testProduct, request: .webRtc)

        #expect(result == .allowAlways)
        #expect(guard_.requestedBatchedPermissions == [.webRtcAccess])
    }

    // MARK: pushNotification

    /// `pushNotification` maps title/text/deeplink/scheduledAt onto the
    /// scheduler and returns its UInt32. The core has already cleared a title
    /// the product may not set, so the bridge passes it through.
    @Test func pushNotificationSchedules() async throws {
        let scheduler = MockNotificationScheduler()
        scheduler.notificationIdToReturn = 99
        let bridge = makeBridge(productId: try! ProductId("push.product.dot"), notificationScheduler: scheduler)

        let notificationId = try await bridge.pushNotification(
            request: HostPushNotificationRequest(text: "hi", deeplink: "d", scheduledAt: nil, title: "Daily Dollar")
        )

        #expect(notificationId == 99)
        #expect(scheduler.scheduledProductId == (try! ProductId("push.product.dot")))
        #expect(scheduler.scheduledTitle == "Daily Dollar")
        #expect(scheduler.scheduledRequest?.text == "hi")
        #expect(scheduler.scheduledRequest?.deeplink == "d")
        #expect(scheduler.scheduledRequest?.scheduledAtMs == nil)
    }

    /// cancelNotification is fire-and-forget (invoked inline on the
    /// dispatcher thread); await the scheduler callback before asserting.
    @Test func cancelNotificationDelegates() async throws {
        let scheduler = MockNotificationScheduler()
        let bridge = makeBridge(notificationScheduler: scheduler)

        await withCheckedContinuation { continuation in
            scheduler.onCancel = { _ in continuation.resume() }
            do {
                try bridge.cancelNotification(id: 77)
            } catch {
                continuation.resume()
                Issue.record("cancelNotification threw: \(error)")
            }
        }

        #expect(scheduler.cancelledNotificationId == 77)
    }

    // MARK: featureSupported

    /// `featureSupported`: known genesis WITH an app-managed connection →
    /// true (aligned with chain_connect); known without connection → false;
    /// unknown → false. Dispatcher-thread path: returns promptly.
    @Test func featureSupportedKnownChainReturnsTrue() async throws {
        let genesis = Data(repeating: 0xAB, count: 32)
        let chainRegistry = MockChainRegistry()
        let remoteChain = ChainMock.makeRemoteChain(name: "TestChain")
        let chainModel = ChainMock.makeChainModel(from: remoteChain, order: 0)
        chainRegistry.chainsByGenesis[genesis.toHex()] = chainModel
        chainRegistry.connectionsByChainId[chainModel.chainId] = MockChainConnection()
        let bridge = makeBridge(chainRegistry: chainRegistry)

        let result = try await bridge.featureSupported(request: .chain(genesisHash: genesis))
        #expect(result)
    }

    @Test func featureSupportedKnownChainWithoutConnectionReturnsFalse() async throws {
        let genesis = Data(repeating: 0xAB, count: 32)
        let chainRegistry = MockChainRegistry()
        let remoteChain = ChainMock.makeRemoteChain(name: "TestChain")
        chainRegistry.chainsByGenesis[genesis.toHex()] = ChainMock.makeChainModel(from: remoteChain, order: 0)
        let bridge = makeBridge(chainRegistry: chainRegistry)

        let result = try await bridge.featureSupported(request: .chain(genesisHash: genesis))
        #expect(!result)
    }

    @Test func featureSupportedUnknownChainReturnsFalse() async throws {
        let bridge = makeBridge(chainRegistry: MockChainRegistry())

        let result = try await bridge.featureSupported(
            request: .chain(genesisHash: Data(repeating: 0xFF, count: 32))
        )
        #expect(!result)
    }

    // MARK: chainConnect

    /// `chainConnect` returns nil for unknown genesis (pool has no matching chain).
    @Test func chainConnectUnknownGenesisReturnsNil() throws {
        let bridge = makeBridge(chainRegistry: MockChainRegistry())

        let connectionId = try bridge.chainConnect(genesisHash: Data(repeating: 0, count: 32))
        #expect(connectionId == nil)
    }

    /// `chainSend` throws for an unknown connection ID. The bridge surfaces the
    /// raw error; the TrUAPIHost `HostCallbackAdapter` maps it to an FFI
    /// `HostRejection` before it reaches the rust core.
    @Test func chainSendUnknownConnectionThrows() {
        let bridge = makeBridge()

        #expect(throws: TrUAPIChainConnectionError.self) {
            try bridge.chainSend(connectionId: 99, request: "{}")
        }
    }

    /// `chainClose` is a no-op for an unknown connection ID (no crash).
    @Test func chainCloseUnknownConnectionNoOp() throws {
        let bridge = makeBridge()
        try bridge.chainClose(connectionId: 99)
    }

    // MARK: confirmUserAction

    /// `confirmUserAction` maps the typed review onto the presentation action
    /// and returns the presenter verdict.
    @Test func confirmUserActionReturnsTrueWhenConfirmed() async throws {
        let presenter = MockConfirmationPresenter()
        presenter.verdictToReturn = true
        let bridge = makeBridge(productId: try! ProductId("confirm.product.dot"), confirmationPresenter: presenter)

        let review = UserConfirmationReview.signRaw(
            .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(signer: "5Ffff", payload: .payload(payload: "hello")),
                watermarked: true
            )
        )
        let result = try await bridge.confirmUserAction(
            review: review,
            requester: .product(productId: try! ProductId("confirm.product.dot"))
        )

        #expect(result)
        #expect(presenter.receivedReview == review)
        #expect(presenter.receivedRequesterName == "confirm.product.dot")
    }

    @Test func confirmUserActionReturnsFalseWhenDenied() async throws {
        let presenter = MockConfirmationPresenter()
        presenter.verdictToReturn = false
        let bridge = makeBridge(confirmationPresenter: presenter)

        let review = UserConfirmationReview.accountAccess(
            AccountAccessReview(requestingProductId: try! ProductId("a.dot"), targetProductId: try! ProductId("b.dot"))
        )
        let result = try await bridge.confirmUserAction(review: review, requester: .product(productId: try! ProductId("a.dot")))

        #expect(!result)
        #expect(presenter.receivedReview == review)
    }

    @Test func confirmUserActionMapsSignVrfReview() async throws {
        let presenter = MockConfirmationPresenter()
        presenter.verdictToReturn = true
        let bridge = makeBridge(confirmationPresenter: presenter)

        let review = UserConfirmationReview.signVrf(
            SignVrfReview(
                callingProductId: try! ProductId("vrf.dot"),
                request: HostAccountSignVrfRequest(
                    account: ProductAccountId(
                        dotNsIdentifier: try! ProductId("vrf.dot"),
                        derivationIndex: .index(0)
                    ),
                    transcriptLabel: Data("label".utf8),
                    items: [VrfTranscriptItem(label: Data("item".utf8), value: Data([1, 2, 3]))]
                )
            )
        )
        let result = try await bridge.confirmUserAction(review: review, requester: .product(productId: try! ProductId("a.dot")))

        #expect(result)
        #expect(presenter.receivedReview == review)
    }

    @Test(arguments: [TrUAPIPermissionDecision.allowOnce, .allowAlways, .deny])
    func confirmPermissionPreservesLifetime(decision: TrUAPIPermissionDecision) async throws {
        let presenter = MockConfirmationPresenter()
        presenter.permissionDecisionToReturn = decision
        let bridge = makeBridge(productId: try! ProductId("caller.dot"), confirmationPresenter: presenter)
        let review = UserConfirmationReview.accountAccess(
            AccountAccessReview(
                requestingProductId: try! ProductId("caller.dot"),
                targetProductId: try! ProductId("target.dot")
            )
        )

        let result = try await bridge.confirmPermission(
            review: review,
            requester: .product(productId: try! ProductId("caller.dot"))
        )

        #expect(result == decision)
        #expect(presenter.receivedReview == review)
        #expect(presenter.receivedRequesterName == "caller.dot")
    }

    // MARK: lookupPreimage

    @Test func lookupPreimageAwaitsFetchOnColdMiss() async throws {
        let stubValue = Data([0xBE, 0xEF])
        let cache = TrUAPIPreimageCache { _ in stubValue }
        let bridge = makeBridge(preimageCache: cache)

        let value = try await bridge.lookupPreimage(key: Data([0x01, 0x02]))

        #expect(value == stubValue)
    }

    // MARK: TrUAPIPreimageCache

    /// When the fetcher returns nil, lookup returns nil, nothing is cached,
    /// and a later lookup retries the fetch.
    @Test func preimageCacheNilFetchReturnsNilAndRetries() async {
        let counter = CallCounter()
        let cache = TrUAPIPreimageCache { _ in
            counter.increment()
            return nil
        }

        let first = await cache.lookup(key: Data([0xAA]))
        let second = await cache.lookup(key: Data([0xAA]))

        #expect(first == nil)
        #expect(second == nil)
        #expect(counter.count == 2)
    }

    /// Concurrent misses for one key coalesce into a single fetch; a later
    /// lookup hits the cache without fetching again. The fetch is gated on an
    /// explicit signal (no wall-clock sleeps): it stays in flight until the
    /// second lookup had a chance to join the coalesced run.
    @Test func preimageCacheCoalescesConcurrentMisses() async {
        let counter = CallCounter()
        let (fetchEntered, enteredContinuation) = AsyncStream<Void>.makeStream()
        let (gate, gateContinuation) = AsyncStream<Void>.makeStream()

        let cache = TrUAPIPreimageCache { _ in
            counter.increment()
            enteredContinuation.yield()
            var gateIterator = gate.makeAsyncIterator()
            _ = await gateIterator.next()
            return Data([0x01])
        }

        let first = Task { await cache.lookup(key: Data([0xBB])) }

        var enteredIterator = fetchEntered.makeAsyncIterator()
        _ = await enteredIterator.next() // the single fetch is now in flight, blocked

        let second = Task { await cache.lookup(key: Data([0xBB])) }
        for _ in 0 ..< 100 {
            await Task.yield()
        } // let `second` reach the coalesced run

        gateContinuation.finish()

        let results = await [first.value, second.value]
        #expect(results == [Data([0x01]), Data([0x01])])
        #expect(counter.count == 1)

        let cached = await cache.lookup(key: Data([0xBB]))
        #expect(cached == Data([0x01]))
        #expect(counter.count == 1)
    }

    @Test func confirmationCancellationResolvesFalse() async {
        let presenter = TrUAPIConfirmationPresenter(
            routerFacade: ProductRoutersFacade.worker()
        )

        let review = UserConfirmationReview.signRaw(
            .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(signer: "5Ffff", payload: .payload(payload: "hello")),
                watermarked: true
            )
        )
        let task = Task {
            await presenter.confirm(review: review, from: PolkadotSigningRequester(name: "test.product.dot", iconUrl: nil))
        }
        task.cancel()
        let verdict = await task.value
        #expect(!verdict)
    }

    @Test func actionConfirmationWithoutPresentationDenies() async {
        let presenter = TrUAPIConfirmationPresenter(
            routerFacade: ProductRoutersFacade.worker()
        )

        let review = UserConfirmationReview
            .productSubtree(ProductSubtreeReview(productId: try! ProductId("test.product.dot")))
        #expect(await presenter.confirm(review: review, from: PolkadotSigningRequester(name: "test.product.dot", iconUrl: nil)) == false)
    }

    // MARK: setExpandedCardCovered

    /// Called through `HostBridge` as the core does: an override whose signature drifts would lose
    /// to the default and answer `.unsupported`.
    @MainActor
    @Test func expandedCardCoverReachesTheCard() async throws {
        let card = StubCoveredCard()
        let bridge: HostBridge = makeBridge(card: card)

        #expect(try await bridge.setExpandedCardCovered(covered: true) == .userMoving)
        #expect(card.requests == [true])
    }

    @MainActor
    @Test func expandedCardCoverIsNotPresentedOnceTheCardIsGone() async throws {
        var card: StubCoveredCard? = StubCoveredCard()
        let bridge: HostBridge = makeBridge(card: card)
        card = nil

        #expect(try await bridge.setExpandedCardCovered(covered: true) == .notPresented)
    }

    // MARK: attach

    /// Not attached: event forwarding is a no-op and must not crash.
    @Test func chainEventForwardingRequiresAttach() {
        let bridge = makeBridge()

        bridge.chainDidReceiveResponse(connectionId: 1, json: "{}")
        bridge.chainDidClose(connectionId: 1)
    }

    /// Plain Swift errors from storage surface as FFI `HostLocalStorageReadError.Unknown`.
    @Test func storageErrorsAreMappedToFfiTypes() {
        let bridge = makeBridge(productStorageFails: true)

        #expect {
            try bridge.storage.read(key: "k")
        } throws: { error in
            guard case HostLocalStorageReadError.Unknown = error else {
                return false
            }
            return true
        }
    }

    /// After `attach`, the bridge sets itself as the chain event handler on
    /// the connection pool. Mocked execution — the Rust cdylib never boots in
    /// unit tests.
    @Test func attachWiresChainEventHandlerOnPool() {
        let chainRegistry = MockChainRegistry()
        let pool = makeRegistryPool(chainRegistry: chainRegistry)
        let bridge = RustProductExecutionBridge(dependencies: .init(
            productId: try! ProductId("test.dot"),
            permissionGuard: MockPermissionGuard(),
            osPermissionAsker: MockOSPermissionAsker(),
            notificationScheduler: MockNotificationScheduler(),
            gameReminders: MockGameReminderScheduler(),
            reminderPermissionAsker: MockReminderPermissionAsker(),
            navigationRouter: MockNavigationRouter(),
            chainRegistry: chainRegistry,
            chainConnections: pool,
            productStorage: TrUAPILocalStorage.createProductLocalStorage(
                productId: try! ProductId("test.dot"),
                defaults: makeTestDefaults()
            ),
            coreStorage: TrUAPILocalStorage.createCoreLocalStorage(defaults: makeTestDefaults()),
            confirmationPresenter: MockConfirmationPresenter(),
            preimageCache: TrUAPIPreimageCache { _ in nil },
            hostProvider: StubHostProvider(),
            themeManager: MockThemeManager(),
            logger: Logger.shared
        ))

        #expect(pool.eventHandler == nil)

        let execution = MockProductExecution()
        bridge.attach(execution)

        #expect(pool.eventHandler === bridge)
    }

    /// After `attach`, chain notify-backs route to the opened execution.
    @Test func chainEventForwardingRoutesToAttachedExecution() {
        let bridge = makeBridge()
        let execution = MockProductExecution()
        bridge.attach(execution)

        bridge.chainDidReceiveResponse(connectionId: 7, json: "{\"ok\":true}")
        bridge.chainDidClose(connectionId: 7)

        #expect(execution.chainResponses.count == 1)
        #expect(execution.chainResponses.first?.0 == 7)
        #expect(execution.chainResponses.first?.1 == "{\"ok\":true}")
        #expect(execution.chainClosed == [7])
    }

    @Test func currentThemeBeforeAttachIsDefaultDark() throws {
        let bridge = makeBridge()

        let current = try bridge.currentTheme()
        #expect(current == HostThemeSubscribeItem(name: ThemeName.default, variant: ThemeVariant.dark))
    }

    @Test func attachReportsManagerThemeAndNotifiesExecution() async throws {
        let themeManager = MockThemeManager(selection: .berlinDay)
        let bridge = makeBridge(themeManager: themeManager)
        let execution = MockProductExecution()
        bridge.attach(execution)

        try await withTimeout(.hangGuard) { await execution.awaitThemeChange() }

        let expected = HostThemeSubscribeItem(
            name: ThemeName.custom(themeManager.theme.id),
            variant: ThemeVariant.light
        )
        let current = try bridge.currentTheme()
        #expect(current == expected)
        #expect(execution.themeChanges == [expected])
    }

    @Test func themeChangeNotifiesAttachedExecution() async throws {
        let themeManager = MockThemeManager(selection: .berlinNight)
        let bridge = makeBridge(themeManager: themeManager)
        let execution = MockProductExecution()
        bridge.attach(execution)
        try await withTimeout(.hangGuard) { await execution.awaitThemeChange() }

        themeManager.select(.app(.berlinDay))
        try await withTimeout(.hangGuard) { await execution.awaitThemeChange() }

        let current = try bridge.currentTheme()
        #expect(execution.themeChanges.map(\.variant) == [ThemeVariant.dark, ThemeVariant.light])
        #expect(execution.themeChanges.last?.name == ThemeName.custom(themeManager.theme.id))
        #expect(current.variant == ThemeVariant.light)
    }

    /// Core storage keys (`Data`) are hex-encoded for the underlying store;
    /// a write then read round-trips through the hex key.
    @Test func coreStorageBackendHexEncodesKeys() throws {
        let bridge = makeBridge()
        let key = Data([0xDE, 0xAD])
        let value = Data([0x01, 0x02, 0x03])

        try bridge.coreStorage.write(key: key, value: value)
        let read = try bridge.coreStorage.read(key: key)

        #expect(read == value)
    }
}

private func gameReminderCall(ringAlarm: Bool) throws -> MockGameReminderScheduler.Call {
    try .init(
        productId: ProductId("game.dot"),
        startsAt: Date(timeIntervalSince1970: 2_000_000_000),
        ringAlarm: ringAlarm,
        addCalendarEvent: true
    )
}

private func gameReminderRefusal(
    _ reason: GameReminderEvent.SkipReason
) throws -> MockGameReminderScheduler.Refusal {
    try .init(productId: ProductId("game.dot"), startsAt: Date(timeIntervalSince1970: 2_000_000_000), reason: reason)
}

/// The reason of the host rejection `body` threw, nil when it returned, or the
/// description of any other error.
private func rejectionReason(_ body: () async throws -> Void) async -> String? {
    do {
        try await body()
        return nil
    } catch let HostRejection.Rejected(reason) {
        return reason
    } catch {
        return "\(error)"
    }
}
