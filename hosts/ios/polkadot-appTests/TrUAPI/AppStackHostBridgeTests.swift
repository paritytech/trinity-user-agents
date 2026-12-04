import Foundation
import Testing
import TrUAPIHost

@testable import polkadot_app

@MainActor
struct AppStackHostBridgeTests {
    /// A copy whose services the app does not run needs the app restarted, which only a stack that has shut down
    /// outranks.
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
    /// the core reports has to reach the banner with what the app runs.
    @Test
    func aStatusTheAppDoesNotRunTheServicesOfShowsTheRestartPrompt() async throws {
        let status = try TrUAPIBundledStack.load().bundledStatus()
        let otherServices = StubStackServices(runsTheCoresServices: false)
        let theSameServices = StubStackServices(runsTheCoresServices: true)

        let afterOtherServices = await shownEvents(for: status, services: otherServices)
        let afterTheSameServices = await shownEvents(for: status, services: theSameServices)

        #expect(otherServices.asked == [status.services()])
        #expect(afterOtherServices == [.shown(.restartRequired)])
        #expect(afterTheSameServices == (status.notice().map { [.shown($0)] } ?? []))
    }
}

private extension AppStackHostBridgeTests {
    func shownEvents(for status: StackStatus, services: StubStackServices) async -> [RecordingNoticeDisplay.Event] {
        let display = RecordingNoticeDisplay()
        let bridge = AppStackHostBridge(
            logger: StubLogger(),
            services: services,
            notices: StackNoticePresenter(display: display)
        )

        bridge.stackChanged(status: status)
        await withCheckedContinuation { continuation in
            DispatchQueue.main.async { continuation.resume() }
        }
        return display.events
    }
}
