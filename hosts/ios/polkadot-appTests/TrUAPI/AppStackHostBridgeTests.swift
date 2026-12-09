import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// The core reports each status from its own thread, and the user has to end up with the notice of the last
    /// one, so the presenter gets the notice of each status in the order the core reported them. The core picks
    /// each for the bridge's audience, so a user sees a stale copy behind a stack that has shut down.
    @Test
    func theNoticesReachThePresenterInTheOrderTheCoreReportedThem() async throws {
        let presenter = RecordingNoticePresenter()
        let bridge = AppStackHostBridge(
            logger: StubLogger(),
            services: StubStackServices(),
            notices: presenter,
            audience: .users
        )
        let statuses = try [status(stale: true, expired: true), status(restartRequired: true), status()]

        await Task.detached {
            for status in statuses {
                bridge.stackChanged(status: status)
            }
        }.value
        await mainQueueRan()

        #expect(presenter.notices == [.stale, .restartRequired, nil])
    }

    /// A copy whose services the app does not run needs the app restarted, which only a stack that has shut down
    /// outranks, as in the core's own order.
    @Test
    func theAppAsksForARestartOnceItRunsOtherServicesThanTheCore() {
        #expect(
            [
                AppStackHostBridge.notice(nil, appRunsTheCoresServices: true),
                AppStackHostBridge.notice(.stale, appRunsTheCoresServices: true),
                AppStackHostBridge.notice(nil, appRunsTheCoresServices: false),
                AppStackHostBridge.notice(.stale, appRunsTheCoresServices: false),
                AppStackHostBridge.notice(.expired, appRunsTheCoresServices: false)
            ] == [nil, .stale, .restartRequired, .restartRequired, .expired]
        )
    }

    /// The restart prompt is the only way the user learns the app calls other services than its core, so each status
    /// the core reports has to reach the presenter with what the app runs.
    @Test
    func aStatusTheAppDoesNotRunTheServicesOfShowsTheRestartPrompt() async throws {
        let status = try status()
        let otherServices = StubStackServices(runsTheCoresServices: false)

        let afterOtherServices = await notices(for: status, services: otherServices)
        let afterTheSameServices = await notices(for: status, services: StubStackServices(runsTheCoresServices: true))

        #expect(otherServices.asked == [status.services()])
        #expect(afterOtherServices == [.restartRequired])
        #expect(afterTheSameServices == [nil])
    }
}

private extension AppStackHostBridgeTests {
    func notices(for status: StackStatus, services: StubStackServices) async -> [StackNotice?] {
        let presenter = RecordingNoticePresenter()
        let bridge = AppStackHostBridge(logger: StubLogger(), services: services, notices: presenter, audience: .users)

        bridge.stackChanged(status: status)
        await mainQueueRan()
        return presenter.notices
    }
}

/// A status of the bundled stack, whose descriptor the bridge reads the services of.
private func status(stale: Bool = false, expired: Bool = false, restartRequired: Bool = false) throws -> StackStatus {
    let bundled = try TrUAPIBundledStack.load().bundledStatus()
    return StackStatus(
        descriptor: bundled.descriptor,
        generation: bundled.generation,
        stale: stale,
        expired: expired,
        restartRequired: restartRequired,
        lastRefresh: nil,
        mismatches: []
    )
}

/// Returns once the main queue has run the blocks submitted to it before this call.
private func mainQueueRan() async {
    await withCheckedContinuation { continuation in
        DispatchQueue.main.async {
            continuation.resume()
        }
    }
}

@MainActor
private final class RecordingNoticePresenter: StackNoticePresenting {
    private(set) var notices: [StackNotice?] = []

    func update(to notice: StackNotice?) {
        notices.append(notice)
    }
}
