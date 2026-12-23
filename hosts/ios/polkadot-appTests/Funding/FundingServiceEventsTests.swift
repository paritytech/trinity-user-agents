import AsyncExtensions
import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The core outlives the tab bar and asks for each screen once: a tab bar
/// drawn later still gets what is unanswered, and no answer is left owing
/// when the screens go away.
@Suite(.timeLimit(.minutes(1)))
struct FundingServiceEventsTests {
    private let intent = FundingFixtures.entryId
    private let ramp = FundingFixtures.provider("ramp")

    @Test
    func aSecondReaderGetsEventsAfterTheFirstIsGone() async throws {
        let service = makeService()
        service.workerCrashing(productId: ramp)
        _ = try await nextEvent(service.subscribeEvents())
        let second = service.subscribeEvents()

        service.closeProviderFrame(providerId: ramp, intent: intent)

        #expect(try await nextEvent(second) == .frameClosed(intent))
    }

    @Test
    func everyOpenReaderGetsAnEvent() async throws {
        let service = makeService()
        let first = service.subscribeEvents()
        let second = service.subscribeEvents()

        service.closeProviderFrame(providerId: ramp, intent: intent)

        #expect(try await nextEvent(first) == .frameClosed(intent))
        #expect(try await nextEvent(second) == .frameClosed(intent))
    }

    @Test
    func aNewReaderStartsWithTheUnansweredScreens() async throws {
        let service = makeService()
        let earlier = service.subscribeEvents()
        let presentation = Task { await service.presentFunding(intent: intent, direction: .in, amount: nil) }
        #expect(try await nextEvent(earlier) == .presentationRequested(intent))
        let frame = presentFrame(on: service)
        #expect(try await nextEvent(service.subscribeEvents(), after: 1) == .presentFrame(intent))

        let replayed = service.subscribeEvents()

        #expect(try await nextEvent(replayed) == .presentationRequested(intent))
        #expect(try await nextEvent(service.subscribeEvents(), after: 1) == .presentFrame(intent))
        service.dismissScreens()
        _ = await (presentation.value, frame.value)
    }

    @Test
    func dismissingTheScreensAnswersTheCore() async throws {
        let service = makeService()
        let presentation = Task { await service.presentFunding(intent: intent, direction: .in, amount: nil) }
        _ = try await nextEvent(service.subscribeEvents())
        let frame = presentFrame(on: service)
        _ = try await nextEvent(service.subscribeEvents(), after: 1)

        service.dismissScreens()

        let outcomes = try await withTimeout(.hangGuard) { await (presentation.value, frame.value) }
        #expect(outcomes.0 == .dismissed)
        #expect(outcomes.1 == .dismissed)
    }

    @Test
    func aStartingSessionRunsOnAfterItsScreensAreDismissed() async throws {
        let runtime = MockFundingRuntime()
        let service = makeService(runtime)
        let presentation = Task { await service.presentFunding(intent: intent, direction: .in, amount: nil) }
        _ = try await nextEvent(service.subscribeEvents())
        try await service.start(intent, provider: nil)

        service.dismissScreens()
        let later = service.subscribeEvents()
        service.workerCrashing(productId: ramp)
        #expect(try await nextEvent(later) == .providerNotWorking(ramp))

        try runtime.hold(#require(FundingFixtures.started().session))
        service.fundingChanged(intent: intent, kind: .session)
        #expect(try await withTimeout(.hangGuard) { await presentation.value } == .started)
    }

    @Test
    func aRequestMadeWithNoReaderWaitsForTheNext() async throws {
        let service = makeService()
        service.dismissScreens()
        let goneBeforeShowingIt = service.subscribeEvents()
        let frame = presentFrame(on: service)
        _ = try await nextEvent(goneBeforeShowingIt)

        #expect(try await nextEvent(service.subscribeEvents()) == .presentFrame(intent))

        service.dismissScreens()
        #expect(try await withTimeout(.hangGuard) { await frame.value } == .dismissed)
    }

    @Test
    func anAskForAScreenIsHandedOverOnce() async throws {
        let runtime = MockFundingRuntime()
        let service = makeService(runtime)
        let started = FundingFixtures.started()
        try runtime.hold(#require(started.session), progress: started.progress)
        runtime.holdFrame(intent)

        service.providerFrameRequested(intent: intent, providerId: ramp)
        let events = service.subscribeEvents()
        #expect(await service.waitingFrames().map(\.entryId) == [intent])

        service.providerFrameRequested(intent: intent, providerId: ramp)
        #expect(try await nextEvent(events) == .frameRequested(intent))
        #expect(await service.waitingFrames().isEmpty)
    }
}

/// An event by the session or provider it is about.
private enum ReceivedEvent: Equatable {
    case presentationRequested(String)
    case frameRequested(String)
    case presentFrame(String)
    case frameClosed(String)
    case providerNotWorking(ProductId)

    init(_ event: FundingEvent) {
        self =
            switch event {
            case let .presentationRequested(entry): .presentationRequested(entry.id)
            case let .frameRequested(request): .frameRequested(request.entryId)
            case let .presentFrame(frame): .presentFrame(frame.entryId)
            case let .frameClosed(entryId): .frameClosed(entryId)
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

    func presentFrame(on service: FundingService) -> Task<FundingFrameOutcome, Never> {
        Task { await service.presentProviderFrame(providerId: ramp, intent: intent, target: .app(route: "/kyc")) }
    }

    func nextEvent(
        _ events: AnyAsyncSequence<FundingEvent>,
        after skipped: Int = 0
    ) async throws -> ReceivedEvent {
        try await withTimeout(.hangGuard) {
            var iterator = events.makeAsyncIterator()
            for _ in 0 ..< skipped {
                _ = try await iterator.next()
            }
            return try ReceivedEvent(#require(await iterator.next()))
        }
    }
}
