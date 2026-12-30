import AsyncExtensions
import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The core outlives the tab bar and asks for each screen once: what no tab
/// bar has read waits for one, what was answered meanwhile is left out, and
/// no answer is left owing when the screens go away.
@Suite(.timeLimit(.minutes(1)))
struct FundingServiceEventsTests {
    private let intent = FundingFixtures.entryId
    private let ramp = FundingFixtures.provider("ramp")

    @Test
    func eventsSentWithNoReaderArriveInOrder() async throws {
        let service = makeService()
        service.workerCrashing(productId: ramp)
        service.closeProviderFrame(providerId: ramp, intent: intent)

        let events = service.subscribeEvents()

        #expect(try await nextEvent(events) == .providerNotWorking(ramp))
        #expect(try await nextEvent(events) == .providerScreenClosed(intent))
    }

    @Test
    func aCancelledReaderLeavesTheEventsToTheNext() async throws {
        let service = makeService()
        let events = service.subscribeEvents()
        let gone = Task { for try await _ in events {} }
        gone.cancel()
        _ = try await withTimeout(.hangGuard) { await gone.result }

        service.closeProviderFrame(providerId: ramp, intent: intent)

        #expect(try await nextEvent(service.subscribeEvents()) == .providerScreenClosed(intent))
    }

    @available(iOS 18.0, *)
    @Test
    func aRequestAnsweredBeforeItIsReadIsNotShown() async throws {
        let service = makeService()
        let executor = SerialTaskExecutor()
        let presentation = Task(executorPreference: executor) {
            await service.presentFunding(intent: intent, direction: .in, amount: nil)
        }
        let screen = Task(executorPreference: executor) {
            await service.presentProviderFrame(providerId: ramp, intent: intent, target: .app(route: "/kyc"))
        }
        // Runs after both asks reached the service and left their events unread.
        await Task(executorPreference: executor) {}.value

        service.dismissPendingRequests()
        service.workerCrashing(productId: ramp)

        #expect(try await nextEvent(service.subscribeEvents()) == .providerNotWorking(ramp))
        _ = await (presentation.value, screen.value)
    }

    @Test
    func dismissingTheScreensAnswersTheCore() async throws {
        let service = makeService()
        var events = service.subscribeEvents().makeAsyncIterator()
        let presentation = Task { await service.presentFunding(intent: intent, direction: .in, amount: nil) }
        _ = try await events.next()
        let screen = presentProviderScreen(on: service)
        _ = try await events.next()

        service.dismissPendingRequests()

        let outcomes = try await withTimeout(.hangGuard) { await (presentation.value, screen.value) }
        #expect(outcomes.0 == .dismissed)
        #expect(outcomes.1 == .dismissed)
    }

    @Test
    func aStartingSessionRunsOnAfterItsScreensAreDismissed() async throws {
        let runtime = MockFundingRuntime()
        let service = makeService(runtime)
        let presentation = Task { await service.presentFunding(intent: intent, direction: .in, amount: nil) }
        #expect(try await nextEvent(service.subscribeEvents()) == .presentationRequested(intent))
        try await service.start(intent, provider: nil)

        service.dismissPendingRequests()
        service.workerCrashing(productId: ramp)
        #expect(try await nextEvent(service.subscribeEvents()) == .providerNotWorking(ramp))

        try runtime.hold(#require(FundingFixtures.started().session))
        service.fundingChanged(intent: intent, kind: .session)
        #expect(try await withTimeout(.hangGuard) { await presentation.value } == .started)
    }

    /// The tab bar shows a notice for each ask it gets, both from the events and from the waiting ones.
    @Test
    func anAskForAScreenReachesEachTabBarOnce() async throws {
        let runtime = MockFundingRuntime()
        let service = makeService(runtime)
        let started = FundingFixtures.started()
        try runtime.hold(#require(started.session), progress: started.progress)
        runtime.holdScreen(intent)

        service.providerFrameRequested(intent: intent, providerId: ramp)
        #expect(await service.pendingScreenRequests().isEmpty)
        #expect(try await nextEvent(service.subscribeEvents()) == .providerScreenRequested(intent))

        service.dismissPendingRequests()
        #expect(await service.pendingScreenRequests().map(\.entryId) == [intent])
    }
}

/// An event by the session or provider it is about.
private enum ReceivedEvent: Equatable {
    case presentationRequested(String)
    case providerScreenRequested(String)
    case presentProviderScreen(String)
    case providerScreenClosed(String)
    case providerNotWorking(ProductId)

    init(_ event: FundingEvent) {
        self =
            switch event {
            case let .presentationRequested(entry): .presentationRequested(entry.id)
            case let .providerScreenRequested(request): .providerScreenRequested(request.entryId)
            case let .presentProviderScreen(screen): .presentProviderScreen(screen.entryId)
            case let .providerScreenClosed(entryId): .providerScreenClosed(entryId)
            case let .providerNotWorking(providerId): .providerNotWorking(providerId)
            }
    }
}

private extension FundingServiceEventsTests {
    func makeService(_ runtime: MockFundingRuntime = MockFundingRuntime()) -> FundingService {
        let service = FundingService(logger: MockLogger())
        service.attach(runtime: runtime)
        return service
    }

    func presentProviderScreen(on service: FundingService) -> Task<FundingFrameOutcome, Never> {
        Task { await service.presentProviderFrame(providerId: ramp, intent: intent, target: .app(route: "/kyc")) }
    }

    func nextEvent(_ events: AnyAsyncSequence<FundingEvent>) async throws -> ReceivedEvent {
        try await withTimeout(.hangGuard) {
            var iterator = events.makeAsyncIterator()
            return try ReceivedEvent(#require(await iterator.next()))
        }
    }
}

/// Runs tasks one at a time in the order they were made.
@available(iOS 18.0, *)
private final class SerialTaskExecutor: TaskExecutor {
    private let queue = DispatchQueue(label: "io.polkadotapp.tests.serial-tasks")

    func enqueue(_ job: consuming ExecutorJob) {
        let unowned = UnownedJob(job)
        queue.async { unowned.runSynchronously(on: self.asUnownedTaskExecutor()) }
    }
}
