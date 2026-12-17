import Foundation
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import UIKit
@testable import polkadot_app
@testable import Products

final class BrowseInteractorTests {
    private func makeHost() -> ProductHost? {
        try? ProductHost.parse("browse.dot", stack: TestStacks.polkadot())
    }

    @Test
    @MainActor
    func resolvesTheBrowseHost() async throws {
        let host = try #require(makeHost())
        let presenter = StubPresenter()
        let interactor = BrowseInteractor(hostProvider: StubProductHostProvider(labelHost: host))
        interactor.presenter = presenter

        interactor.resolveBrowseHost()

        try await presenter.waitForOutcome()

        #expect(presenter.didResolveCallCount == 1)
        #expect(presenter.lastResolvedHost?.name == host.name)
    }

    @Test
    @MainActor
    func failsWhenTheLabelNamesNoHost() async throws {
        let presenter = StubPresenter()
        let interactor = BrowseInteractor(hostProvider: StubProductHostProvider(labelHost: nil))
        interactor.presenter = presenter

        interactor.resolveBrowseHost()

        try await presenter.waitForOutcome()

        #expect(presenter.didFailResolveCallCount == 1)
        #expect(presenter.didResolveCallCount == 0)
    }

    @Test
    @MainActor
    func passesCorrectLabel() async throws {
        let stub = StubProductHostProvider(labelHost: nil)
        let presenter = StubPresenter()
        let interactor = BrowseInteractor(hostProvider: stub)
        interactor.presenter = presenter

        interactor.resolveBrowseHost()

        try await presenter.waitForOutcome()

        #expect(stub.lastLabel == AppConfig.DotNs.dotNsBrowse)
    }
}

// MARK: - Stubs

@MainActor
private final class StubPresenter: BrowseInteractorOutputProtocol {
    var didResolveCallCount = 0
    var didFailResolveCallCount = 0
    var lastResolvedHost: ProductHost?

    private let outcomes: AsyncStream<Void>
    private let outcomeContinuation: AsyncStream<Void>.Continuation

    init() {
        (outcomes, outcomeContinuation) = AsyncStream<Void>.makeStream()
    }

    /// Returns once the interactor has reported an outcome, failing rather than hanging if it never does.
    func waitForOutcome() async throws {
        try await withTimeout(.hangGuard) { [outcomes] in
            for await _ in outcomes {
                return
            }
            throw CancellationError()
        }
    }

    func didResolve(host: ProductHost) {
        didResolveCallCount += 1
        lastResolvedHost = host
        outcomeContinuation.yield()
    }

    func didFailResolving() {
        didFailResolveCallCount += 1
        outcomeContinuation.yield()
    }
}
