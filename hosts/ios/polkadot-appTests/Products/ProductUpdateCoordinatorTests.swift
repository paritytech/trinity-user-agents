import enum TrUAPIHost.ExecutableKind
import struct TrUAPIHost.ProductId
import Foundation
import FoundationExt
import Products
import Testing
@testable import polkadot_app

@MainActor
struct ProductUpdateCoordinatorTests {
    private static let productId = try! ProductId("shop.dot")
    private nonisolated static let appId = try! ProductId("app.shop.dot")
    private static let workerId = try! ProductId("worker.shop.dot")
    private static let otherAppId = try! ProductId("app.other.dot")
    private static let privilegedId = try! ProductId("dim2.dot")

    private let loader = StubProductContentLoader()
    private let workerReloader = StubProductWorkerReloader()
    private let notice = StubProductUpdateNoticePresenter()
    private let privileged = StubPrivilegedProducts()
    private let privilegedDiagnostic = RecordingIssueDiagnostic()
    private let activity = ApplicationActivityStub(isInBackground: true)
    private let coordinator: ProductUpdateCoordinator
    private let first = StubSPAProductReloader()
    private let second = StubSPAProductReloader()

    init() {
        coordinator = ProductUpdateCoordinator(
            contentLoader: loader,
            workerReloader: workerReloader,
            noticePresenter: notice,
            activity: activity,
            privilegedProducts: privileged,
            logger: Logger.shared,
            privilegedProductsDiagnostic: privilegedDiagnostic
        )
    }

    @Test func workerUpdateIsAppliedAndReloadsTheWorker() async {
        let update = Self.makeUpdate(contentId: Self.workerId)
        coordinator.start()

        loader.simulate(update: update)
        await workerReloader.waitForReloads(1)

        #expect(loader.appliedUpdates == [update])
        #expect(workerReloader.reloadedIds == [Self.productId])
        #expect(notice.shownProductNames.isEmpty)
    }

    @Test func appUpdateWithNoOpenSPAIsAppliedWithoutReloadingTheWorker() async {
        let update = Self.makeUpdate()
        coordinator.start()

        await deliver(update)

        #expect(loader.appliedUpdates.first == update)
        #expect(workerReloader.reloadedIds.isEmpty)
    }

    @Test func legacyBaseNameUpdateReloadsTheWorker() async {
        coordinator.start()

        loader.simulate(update: Self.makeUpdate(contentId: Self.productId))
        await workerReloader.waitForReloads(1)

        #expect(workerReloader.reloadedIds == [Self.productId])
    }

    @Test func updateForAnOpenProductShowsTheNoticeInsteadOfApplying() async {
        register(first)
        coordinator.start()

        loader.simulate(update: Self.makeUpdate())
        await notice.waitForShows(1)

        #expect(notice.shownProductNames == ["Shop"])
        #expect(notice.shownProductIds == [Self.productId])
        #expect(loader.appliedUpdates.isEmpty)
        #expect(first.serveCount == 0)
    }

    @Test func tappingUpdateAppliesAndReloadsEveryOpenSPA() async {
        register(first)
        register(second)
        coordinator.start()

        let update = Self.makeUpdate()
        loader.simulate(update: update)
        await notice.waitForShows(1)

        notice.simulateUpdate()
        await loader.waitForApplies(1)
        await first.waitForServes(1)
        await second.waitForServes(1)

        #expect(loader.appliedUpdates == [update])
        #expect(!notice.isShowing)
    }

    @Test func dismissedUpdateIsAppliedOnceTheLastSPACloses() async {
        let firstId = register(first)
        let secondId = register(second)
        coordinator.start()

        let update = Self.makeUpdate()
        loader.simulate(update: update)
        await notice.waitForShows(1)

        notice.simulateDismiss()
        coordinator.unregister(firstId)
        await deliver(Self.makeUpdate(contentId: Self.otherAppId))

        #expect(!notice.isShowing)
        #expect(!loader.appliedUpdates.contains(update))

        coordinator.unregister(secondId)
        // Both releases `deliver` sent are applied too, in either order.
        await loader.waitForApplies(3)

        #expect(loader.appliedUpdates.contains(update))
        #expect(first.serveCount == 0)
        #expect(second.serveCount == 0)
    }

    @Test func updateOfAnotherExecutableOfAnOpenProductIsApplied() async {
        register(first)
        coordinator.start()

        let update = Self.makeUpdate(contentId: Self.workerId)
        loader.simulate(update: update)
        await workerReloader.waitForReloads(1)

        #expect(loader.appliedUpdates == [update])
        #expect(notice.shownProductNames.isEmpty)
    }

    @Test func refreshWithAPendingUpdateAppliesIt() async {
        register(first)
        coordinator.start()

        loader.simulate(update: Self.makeUpdate())
        await notice.waitForShows(1)

        #expect(coordinator.applyPendingUpdate(of: Self.appId))
        await first.waitForServes(1)

        #expect(!coordinator.applyPendingUpdate(of: Self.appId))
    }

    @Test func supersededContentIsRemovedKeepingWhatOpenSPAsServeAndPendingUpdates() async {
        first.servedContentHash = "01"
        register(first)
        coordinator.start()

        loader.simulate(update: Self.makeUpdate())
        await notice.waitForShows(1)
        loader.simulate(update: Self.makeUpdate(contentId: Self.workerId))
        await loader.waitForRemovals(2)

        #expect(loader.keptHashesOnRemoval == [["01"], ["01", "02"]])
    }

    @Test func returningToTheForegroundRefreshesOpenProducts() async {
        register(first)
        coordinator.start()

        activity.enterForeground()
        await loader.waitForRefreshes(1)

        #expect(loader.refreshedIds == [Self.productId])
    }

    @Test func returningToTheForegroundRefreshesPrivilegedProductsWithNothingOpen() async {
        privileged.targets = [Self.makeTarget(kinds: [.app, .worker])]
        coordinator.start()

        activity.enterForeground()
        await loader.waitForRefreshes(1)

        #expect(loader.refreshedIds == [Self.privilegedId])
        #expect(loader.refreshedKinds == [[.app, .worker]])
    }

    /// A privileged product may never have been opened, so only the refresh that names its kinds
    /// downloads it: a second one without them would add nothing and could answer first.
    @Test func privilegedProductWithAnOpenSPAIsRefreshedOnlyWithItsKinds() async {
        privileged.targets = [PrivilegedProducts.RefreshTarget(productId: Self.productId, kinds: [.app])]
        register(first)
        coordinator.start()

        activity.enterForeground()
        await loader.waitForRefreshes(1)
        activity.enterForeground()
        await loader.waitForRefreshes(2)

        #expect(loader.refreshedKinds == [[.app], [.app]])
    }

    @Test func launchInTheForegroundRefreshesPrivilegedProducts() async {
        privileged.targets = [Self.makeTarget(kinds: [.app, .widget, .worker])]
        activity.enterForeground()

        coordinator.start()
        await loader.waitForRefreshes(1)

        #expect(loader.refreshedIds == [Self.privilegedId])
        #expect(loader.refreshedKinds == [[.app, .widget, .worker]])
    }

    /// A launch in the background downloads nothing, so the first return to the foreground is the
    /// one refresh the product gets, not a second on top of a launch refresh.
    @Test func launchInTheBackgroundLeavesTheRefreshToTheFirstReturnToTheForeground() async {
        privileged.targets = [Self.makeTarget(kinds: [.app])]
        coordinator.start()

        activity.enterForeground()
        await loader.waitForRefreshes(1)

        #expect(privileged.readCount == 1)
    }

    /// An unreadable list skips every privileged download with nothing on screen to show it, so it
    /// is reported, and an open product is still refreshed.
    @Test func unreadablePrivilegedProductsAreReportedAndOpenProductsStillRefresh() async {
        privileged.failure = URLError(.notConnectedToInternet)
        register(first)
        coordinator.start()

        activity.enterForeground()
        await loader.waitForRefreshes(1)

        #expect(loader.refreshedIds == [Self.productId])
        #expect(privilegedDiagnostic.failureCount == 1)
    }
}

private extension ProductUpdateCoordinatorTests {
    @discardableResult
    func register(_ reloader: StubSPAProductReloader) -> UUID {
        coordinator.register(productId: Self.productId, contentId: Self.appId, displayName: "Shop", reloader: reloader)
    }

    /// Updates are handled in arrival order, so applying the next one means `update` was handled.
    func deliver(_ update: ExecutableRelease) async {
        let applied = loader.appliedUpdates.count

        loader.simulate(update: update)
        loader.simulate(update: Self.makeUpdate(contentId: Self.otherAppId))
        await loader.waitForApplies(applied + 1)
    }

    static func makeTarget(kinds: Set<ExecutableKind>) -> PrivilegedProducts.RefreshTarget {
        PrivilegedProducts.RefreshTarget(productId: privilegedId, kinds: kinds)
    }

    static func makeUpdate(contentId: ProductId = appId) -> ExecutableRelease {
        ExecutableRelease(
            contentId: contentId,
            archive: DotNsResolvedContent(contentHash: "02", localURL: URL(fileURLWithPath: "/content/02"))
        )
    }
}

@MainActor
private final class StubPrivilegedProducts: PrivilegedProductsProviding {
    var targets: [PrivilegedProducts.RefreshTarget] = []
    var failure: Error?
    private(set) var readCount = 0

    func refreshTargets() async throws -> [PrivilegedProducts.RefreshTarget] {
        readCount += 1

        if let failure {
            throw failure
        }

        return targets
    }
}
