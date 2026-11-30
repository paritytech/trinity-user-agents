import Foundation
import Testing
import Operation_iOS
import SubstrateSdk
import TrUAPIHost
import MessageExchangeKit

@testable import polkadot_app

// MARK: - Mocks

private final class InMemoryHandledRequestRepositoryFactory: SSOHandledRequestRepositoryMaking {
    let repository = InMemoryDataProviderRepository<SSOHandledRequest>()

    func createRepository() -> AnyDataProviderRepository<SSOHandledRequest> {
        AnyDataProviderRepository(repository)
    }

    func fetchAll() async throws -> [SSOHandledRequest] {
        try await repository.fetchAllOperation(with: .init()).asyncExecute()
    }

    func seed(messageId: String) async throws {
        try await repository
            .saveOperation({ [SSOHandledRequest(messageId: messageId)] }, { [] })
            .asyncExecute()
    }
}

/// Records the messages the processing context dispatches to it and lets tests
/// suspend until a target count has been handled (the context processes on a
/// detached task, so `handleMessages` returning does not imply completion).
private actor SpyRequestHandler: SSORequestHandling {
    typealias Message = SSOTrUAPIRequest

    private(set) var handledIds: [String] = []
    private var waiters: [(threshold: Int, continuation: CheckedContinuation<Void, Never>)] = []

    nonisolated func canHandle(_: SSOTrUAPIRequest) -> Bool { true }

    func handle(message: SSOTrUAPIRequest, from _: PolkadotSignInHost) async {
        record(message.messageId)
    }

    func record(_ messageId: String) {
        handledIds.append(messageId)
        resumeSatisfiedWaiters()
    }

    func waitForHandled(count: Int) async {
        if handledIds.count >= count { return }
        await withCheckedContinuation { continuation in
            waiters.append((threshold: count, continuation: continuation))
        }
    }

    private func resumeSatisfiedWaiters() {
        waiters.removeAll { waiter in
            guard handledIds.count >= waiter.threshold else { return false }
            waiter.continuation.resume()
            return true
        }
    }
}

private final class StubPairedSession: SSOPairedSessionServing, @unchecked Sendable {
    var control: (Data) throws -> SsoRequestOutcome? = { _ in nil }
    var request: (Data) async throws -> PairedSsoOutcome = { _ in .ignored }

    func handleControl(_ message: Data) throws -> SsoRequestOutcome? {
        try control(message)
    }

    func answer(_ message: Data) async throws -> PairedSsoOutcome {
        try await request(message)
    }
}

private actor RawMessageSender: PolkadotHostMessageSending {
    private(set) var postedMessages: [SSORawHostMessage] = []

    func setExchangeService(_: AnyMessageExchangeService<OpaqueSSORawHostMessage>) async {}

    func postMessage(_ message: SSORawHostMessage, to _: PolkadotSignInHost) async throws {
        postedMessages.append(message)
    }

    func handleDidPostMessages(_: [SSORawHostMessage], withError _: Error?) async {}

    func cancelPendingMessages(excluding _: Set<String>) async {}
}

private actor FailingMessageSender: PolkadotHostMessageSending {
    func setExchangeService(_: AnyMessageExchangeService<OpaqueSSORawHostMessage>) async {}

    func postMessage(_: SSORawHostMessage, to _: PolkadotSignInHost) async throws {
        throw PolkadotHostMessageError.submissionFailed
    }

    func handleDidPostMessages(_: [SSORawHostMessage], withError _: Error?) async {}

    func cancelPendingMessages(excluding _: Set<String>) async {}
}

private struct UnexpectedDisconnectApplier: SSORemoteDisconnectApplying {
    func applyDisconnect(from _: PolkadotSignInHost) async {
        Issue.record("The request must not disconnect its peer")
    }
}

private actor RecordingDisconnectApplier: SSORemoteDisconnectApplying {
    private(set) var disconnected: [Data] = []

    func applyDisconnect(from host: PolkadotSignInHost) async {
        disconnected.append(host.accountId)
    }
}

private struct UnexpectedRekeyApplier: SSORekeyApplying {
    func applyRekey(from _: PolkadotSignInHost, to _: PairedSsoPeer) async {
        Issue.record("The request must not move its peer to new keys")
    }
}

private actor RecordingRekeyApplier: SSORekeyApplying {
    private(set) var rekeyed: [PairedSsoPeer] = []

    func applyRekey(from _: PolkadotSignInHost, to device: PairedSsoPeer) async {
        rekeyed.append(device)
    }
}

// MARK: - Helpers

private func makeHost(accountId: Data = Data(repeating: 0x01, count: 32)) -> PolkadotSignInHost {
    PolkadotSignInHost(
        accountId: accountId,
        publicKey: Data(repeating: 0x02, count: 32),
        name: "TestHost",
        iconUrl: nil
    )
}

private func makeRawMessage(messageId: String, body: [UInt8] = [0xAA]) throws -> SSORawHostMessage {
    let encoder = ScaleEncoder()
    try messageId.encode(scaleEncoder: encoder)
    var data = encoder.encode()
    data.append(contentsOf: body)
    return try SSORawHostMessage(rawBytes: data)
}

private func makeMessageHandler(
    spy: SpyRequestHandler,
    repositoryFactory: InMemoryHandledRequestRepositoryFactory,
    isKeyChange: @escaping (Data) -> Bool = { _ in false }
) -> SSOTrUAPIMessageHandler {
    let context = SSORequestProcessingContext<SSOTrUAPIRequest>(
        handlers: [spy],
        logger: MockLogger()
    )
    return SSOTrUAPIMessageHandler(
        processingContext: context,
        handledRequestRepositoryFactory: repositoryFactory,
        isKeyChange: isKeyChange,
        logger: MockLogger()
    )
}

private func makeRequestHandler(
    sender: any PolkadotHostMessageSending<SSORawHostMessage>,
    disconnectApplier: SSORemoteDisconnectApplying = UnexpectedDisconnectApplier(),
    rekeyApplier: SSORekeyApplying = UnexpectedRekeyApplier()
) -> SSOTrUAPIRequestHandler {
    SSOTrUAPIRequestHandler(
        sender: sender,
        disconnectApplier: disconnectApplier,
        rekeyApplier: rekeyApplier,
        logger: MockLogger()
    )
}

// MARK: - Tests

@Suite("SSOTrUAPIMessageHandler Tests")
struct SSOTrUAPIMessageHandlerTests {
    @Test("Fresh messages are enqueued into the context and marked handled")
    func freshMessagesEnqueuedAndMarked() async throws {
        let spy = SpyRequestHandler()
        let repositoryFactory = InMemoryHandledRequestRepositoryFactory()
        let handler = makeMessageHandler(spy: spy, repositoryFactory: repositoryFactory)

        let first = try makeRawMessage(messageId: "fresh-1")
        let second = try makeRawMessage(messageId: "fresh-2")

        await handler.handleMessages([first, second], from: makeHost(), session: StubPairedSession())
        await spy.waitForHandled(count: 2)

        let handledIds = await spy.handledIds
        #expect(handledIds == ["fresh-1", "fresh-2"])

        let marked = try await repositoryFactory.fetchAll().map(\.messageId)
        #expect(Set(marked) == ["fresh-1", "fresh-2"])
    }

    @Test("Already-handled messageId is filtered before reaching the context")
    func duplicateMessageIdFilteredBeforeContext() async throws {
        let spy = SpyRequestHandler()
        let repositoryFactory = InMemoryHandledRequestRepositoryFactory()
        try await repositoryFactory.seed(messageId: "dup")

        let handler = makeMessageHandler(spy: spy, repositoryFactory: repositoryFactory)

        let duplicate = try makeRawMessage(messageId: "dup")
        let fresh = try makeRawMessage(messageId: "fresh")

        await handler.handleMessages([duplicate, fresh], from: makeHost(), session: StubPairedSession())
        await spy.waitForHandled(count: 1)

        let handledIds = await spy.handledIds
        #expect(handledIds == ["fresh"])
    }

    @Test(
        "Cancel reaches an active request while ordinary requests keep FIFO order across peers",
        .timeLimit(.minutes(1))
    )
    func cancellationBypassesTheSharedQueue() async throws {
        let events = SpyRequestHandler()
        let sender = RawMessageSender()
        let firstService = StubPairedSession()
        let secondService = StubPairedSession()
        let cancellation = AsyncStream.makeStream(of: Void.self)
        var cancelWasHandled = false
        firstService.control = { message in
            guard try SSORawHostMessage(rawBytes: message).messageId == "cancel" else { return nil }
            cancelWasHandled = true
            cancellation.continuation.yield(())
            cancellation.continuation.finish()
            return .ignored
        }
        firstService.request = { message in
            let id = try SSORawHostMessage(rawBytes: message).messageId
            if id == "first" {
                await events.record("first-started")
                var iterator = cancellation.stream.makeAsyncIterator()
                _ = await iterator.next()
                await events.record("first-cancelled")
            } else {
                await events.record("first-peer:\(id)")
            }
            return .ignored
        }
        secondService.request = { message in
            let id = try SSORawHostMessage(rawBytes: message).messageId
            await events.record("second-peer:\(id)")
            return .ignored
        }
        let requestHandler = makeRequestHandler(sender: sender)
        let repository = InMemoryHandledRequestRepositoryFactory()
        let handler = SSOTrUAPIMessageHandler(
            processingContext: SSORequestProcessingContext(handlers: [requestHandler], logger: MockLogger()),
            handledRequestRepositoryFactory: repository,
            logger: MockLogger()
        )
        try await handler.handleMessages(
            [makeRawMessage(messageId: "first")],
            from: makeHost(),
            session: firstService
        )
        await events.waitForHandled(count: 1)
        try await handler.handleMessages(
            [makeRawMessage(messageId: "second")],
            from: makeHost(accountId: Data(repeating: 3, count: 32)),
            session: secondService
        )
        try await handler.handleMessages(
            [makeRawMessage(messageId: "third"), makeRawMessage(messageId: "cancel")],
            from: makeHost(),
            session: firstService
        )
        #expect(cancelWasHandled)
        if !cancelWasHandled { cancellation.continuation.finish() }
        await events.waitForHandled(count: 4)
        #expect(await events.handledIds == [
            "first-started",
            "first-cancelled",
            "second-peer:second",
            "first-peer:third"
        ])
        let marked = try await repository.fetchAll().map(\.messageId)
        #expect(Set(marked) == ["first", "second", "third", "cancel"])
    }

    @Test("Wallet results, including not-connected replies, reach the peer")
    func walletResponseIsPosted() async throws {
        let session = StubPairedSession()
        let message = try makeRawMessage(messageId: "response")
        session.request = { _ in .respond(messages: [message.rawBytes]) }
        let sender = RawMessageSender()
        let handler = makeRequestHandler(sender: sender)

        await handler.handle(message: SSOTrUAPIRequest(message: message, session: session), from: makeHost())

        #expect(await sender.postedMessages == [message])
    }

    /// A pairing host whose answer to a key change was lost sends the same change again under the
    /// same message id, so a key change must reach the core on every delivery.
    @Test("A key change reaches the context even under a handled message id")
    func keyChangeBypassesHandledFilter() async throws {
        let spy = SpyRequestHandler()
        let repositoryFactory = InMemoryHandledRequestRepositoryFactory()
        try await repositoryFactory.seed(messageId: "rotate")
        try await repositoryFactory.seed(messageId: "dup")
        let keyChange = try makeRawMessage(messageId: "rotate", body: [0xBB])
        let handler = makeMessageHandler(
            spy: spy,
            repositoryFactory: repositoryFactory,
            isKeyChange: { $0 == keyChange.rawBytes }
        )

        try await handler.handleMessages(
            [keyChange, makeRawMessage(messageId: "dup")],
            from: makeHost(),
            session: StubPairedSession()
        )
        await spy.waitForHandled(count: 1)

        #expect(await spy.handledIds == ["rotate"])
    }

    /// The pairing host learns of the change on its old keys before the app moves to the new ones.
    @Test("A served key change posts its answer, then moves the host to the new keys")
    func keyChangePostsThenRekeys() async throws {
        let answer = try makeRawMessage(messageId: "answer")
        let disconnect = try makeRawMessage(messageId: "disconnect")
        let device = PairedSsoPeer(
            statementAccountId: Data(repeating: 0x05, count: 32),
            encryptionPublicKey: Data(repeating: 0x06, count: 32)
        )
        let session = StubPairedSession()
        session.request = { _ in .rekeyed(messages: [answer.rawBytes, disconnect.rawBytes], device: device) }
        let sender = RawMessageSender()
        let rekeyApplier = RecordingRekeyApplier()
        let handler = makeRequestHandler(sender: sender, rekeyApplier: rekeyApplier)

        try await handler.handle(
            message: SSOTrUAPIRequest(message: makeRawMessage(messageId: "rotate"), session: session),
            from: makeHost()
        )

        #expect(await sender.postedMessages == [answer, disconnect])
        #expect(await rekeyApplier.rekeyed == [device])
    }

    /// The core recorded the change before answering, so a host left on its old keys would never be served
    /// again; the pairing host sends the change again on the old keys if it missed the answer.
    @Test("A served key change moves the host even when posting its answer fails")
    func keyChangeRekeysWhenPostFails() async throws {
        let device = PairedSsoPeer(
            statementAccountId: Data(repeating: 0x05, count: 32),
            encryptionPublicKey: Data(repeating: 0x06, count: 32)
        )
        let session = StubPairedSession()
        session.request = { _ in .rekeyed(messages: [Data([0x00])], device: device) }
        let rekeyApplier = RecordingRekeyApplier()
        let handler = makeRequestHandler(sender: FailingMessageSender(), rekeyApplier: rekeyApplier)

        try await handler.handle(
            message: SSOTrUAPIRequest(message: makeRawMessage(messageId: "rotate"), session: session),
            from: makeHost()
        )

        #expect(await rekeyApplier.rekeyed == [device])
    }

    /// An expired pairing is told so, then torn down, as the core's own transport does.
    @Test("An ended pairing posts what the core returns, then tears the host down")
    func endedPairingPostsThenTearsDown() async throws {
        let disconnect = try makeRawMessage(messageId: "disconnect")
        let session = StubPairedSession()
        session.request = { _ in .ended(exit: .expired, messages: [disconnect.rawBytes]) }
        let sender = RawMessageSender()
        let disconnectApplier = RecordingDisconnectApplier()
        let host = makeHost()
        let handler = makeRequestHandler(sender: sender, disconnectApplier: disconnectApplier)

        try await handler.handle(
            message: SSOTrUAPIRequest(message: makeRawMessage(messageId: "request"), session: session),
            from: host
        )

        #expect(await sender.postedMessages == [disconnect])
        #expect(await disconnectApplier.disconnected == [host.accountId])
    }
}
