@testable import polkadot_app
import Foundation
import MessageExchangeKit
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import SubstrateSdk
import Testing

@Suite(.timeLimit(.minutes(1)))
struct DeviceTransferPeerContextTests {
    private let components = TransferContextComponents()
    private let rejections = AsyncStream.makeStream(of: Void.self)
    private let clock = ManualClock()
    private let diagnostic = RecordingIssueDiagnostic()
    private let firstRestartDelay = DeviceSyncRestartDelayPolicy().delay(forAttempt: 1)

    @Test("A completed transfer ends the run and closes the signaling session")
    func completedTransferEndsRun() async throws {
        try await makeContext().run { _ in }

        #expect(components.flowCount == 1)
        #expect(components.transport?.didClose == true)
    }

    @Test("A dropped connection is replaced after the restart delay and the transfer completes on the next one")
    func droppedConnectionIsReplaced() async throws {
        let attempts = DeviceSyncTestEventRecorder<Void>()
        let context = makeContext()

        let run = Task {
            try await context.run { _ in
                attempts.record(())
                if attempts.snapshot.count == 1 { throw DeviceTransferRunError.disconnected }
            }
        }
        await clock.resumeSleep(for: firstRestartDelay)
        try await run.value

        #expect(components.flowCount == 2)
    }

    @Test("A reconnect from the other phone replaces the attempt in progress at once, without a restart delay")
    func reconnectReplacesAttempt() async throws {
        let delegate = DeviceSyncPeerSessionDelegate(peerLogger: MockLogger())
        let context = makeContext(sessionDelegate: delegate)
        let attempts = DeviceSyncTestEventRecorder<Void>()
        let components = components
        let clock = clock

        try await context.run { _ in
            attempts.record(())
            guard attempts.snapshot.count == 1 else { return }

            let session = try #require(components.session)
            try await session.send([.offer(SdpCoderTests.validOfferSdp)])
            let offerId = try #require(await session.currentReconnectOfferId())
            try Self.deliverReconnected(offerId: offerId, to: delegate)
            try await clock.sleep(for: .seconds(30))
        }

        #expect(components.flowCount == 2)
        #expect(clock.pendingSleepCount(for: firstRestartDelay) == 0)
    }

    @Test("Once the other phone answered, attempts that keep failing before the channel opens end the run")
    func failedConnectionsEndRun() async throws {
        let delegate = DeviceSyncPeerSessionDelegate(peerLogger: MockLogger())
        let context = makeContext(sessionDelegate: delegate, failedConnectionsLimit: 3)
        let policy = DeviceSyncRestartDelayPolicy()
        let answers = DeviceSyncTestEventRecorder<Void>()
        try Self.answerPeer(delegate)

        let run = Task {
            try await context.run(onEvent: { if $0 == .peerFound { answers.record(()) } }) { _ in
                _ = await answers.waitForCount(1)
                throw FailedAttemptError()
            }
        }
        await clock.resumeSleep(for: policy.delay(forAttempt: 1))
        await clock.resumeSleep(for: policy.delay(forAttempt: 2))

        await #expect(throws: DeviceTransferRunError.connectionFailed) { try await run.value }
        #expect(components.flowCount == 3)
        #expect(diagnostic.failureCount == 3)
    }

    @Test(
        "Before the other phone answers, failing attempts never end the run; the idle deadline does",
        arguments: [SilentPeerFailure.timeout, .disconnect]
    )
    func silentPeerKeepsRetryingUntilTheIdleDeadline(failure: SilentPeerFailure) async throws {
        let context = makeContext(failedConnectionsLimit: 3)
        let retryDelay = DeviceSyncRestartDelayPolicy().delay(forAttempt: 1)

        let run = Task { try await context.run { _ in throw failure.error } }
        for _ in 1 ... 6 {
            await clock.resumeSleep(for: retryDelay)
        }
        await clock.resumeSleep(for: DeviceTransferConstants.runIdleTimeout)

        await #expect(throws: DeviceTransferContextError.idleTimeout) { try await run.value }
        #expect(components.flowCount >= 7)
        #expect(diagnostic.failureCount == 0)
    }

    @Test("A channel that opened and dropped resets the count and is not a failed attempt itself")
    func droppedChannelIsNotAFailedAttempt() async throws {
        let delegate = DeviceSyncPeerSessionDelegate(peerLogger: MockLogger())
        let context = makeContext(sessionDelegate: delegate, failedConnectionsLimit: 2)
        let attempts = DeviceSyncTestEventRecorder<Void>()
        let openings = DeviceSyncTestEventRecorder<Void>()
        let answers = DeviceSyncTestEventRecorder<Void>()
        try Self.answerPeer(delegate)

        let run = Task {
            try await context.run(onEvent: { event in
                if event == .channelOpened { openings.record(()) }
                if event == .peerFound { answers.record(()) }
            }) { flow in
                attempts.record(())
                _ = await answers.waitForCount(1)
                guard attempts.snapshot.count == 1 else { throw FailedAttemptError() }

                let mock = try #require(flow as? MockDevicePeerConnectionFlow)
                await mock.sendState(.connected)
                _ = await openings.waitForCount(1)
                throw DeviceTransferRunError.disconnected
            }
        }
        for _ in 1 ... 2 {
            await clock.resumeSleep(for: firstRestartDelay)
        }

        await #expect(throws: DeviceTransferRunError.connectionFailed) { try await run.value }
        #expect(components.flowCount == 3)
        #expect(diagnostic.recoveryCount == 1)
        #expect(diagnostic.failureCount == 2)
        #expect(diagnostic.lastCounters == ["attempts": 2])
    }

    @Test("An attempt that opened the channel starts the count over, with the restart delay starting over")
    func openedChannelKeepsRunGoing() async throws {
        let delegate = DeviceSyncPeerSessionDelegate(peerLogger: MockLogger())
        let context = makeContext(sessionDelegate: delegate, failedConnectionsLimit: 3)
        let attempts = DeviceSyncTestEventRecorder<Void>()
        let openings = DeviceSyncTestEventRecorder<Void>()
        let answers = DeviceSyncTestEventRecorder<Void>()
        try Self.answerPeer(delegate)

        let run = Task {
            try await context.run(onEvent: { event in
                if event == .channelOpened { openings.record(()) }
                if event == .peerFound { answers.record(()) }
            }) { flow in
                attempts.record(())
                _ = await answers.waitForCount(1)
                let attempt = attempts.snapshot.count
                guard attempt <= 4 else { return }

                let mock = try #require(flow as? MockDevicePeerConnectionFlow)
                await mock.sendState(.connected)
                _ = await openings.waitForCount(attempt)
                throw FailedAttemptError()
            }
        }
        for _ in 1 ... 4 {
            await clock.resumeSleep(for: firstRestartDelay)
        }
        try await run.value

        #expect(components.flowCount == 5)
        #expect(diagnostic.failureCount == 0)
    }

    @Test("An abort from the other phone ends the run without another connection")
    func abortEndsRun() async throws {
        await #expect(throws: DeviceTransferRunError.aborted(.userCancelled)) {
            try await makeContext().run { _ in throw DeviceTransferRunError.aborted(.userCancelled) }
        }

        #expect(components.flowCount == 1)
    }

    @Test("A rejection ends the run while the connection is still being set up")
    func rejectionEndsRun() async throws {
        let context = makeContext()
        let continuation = rejections.continuation
        let clock = clock

        await #expect(throws: DeviceTransferContextError.rejected) {
            try await context.run { _ in
                continuation.yield()
                try await clock.sleep(for: .seconds(30))
            }
        }
    }

    @Test("An open data channel stops the idle deadline")
    func openChannelStopsIdleDeadline() async throws {
        let events = DeviceSyncTestEventRecorder<DeviceTransferRunEvent>()
        let clock = clock

        try await makeContext().run(onEvent: { events.record($0) }) { flow in
            let mock = try #require(flow as? MockDevicePeerConnectionFlow)
            await clock.waitForSleep(for: DeviceTransferConstants.runIdleTimeout)

            await mock.sendState(.connected)
            _ = await events.waitForCount(1)

            #expect(events.snapshot == [.channelOpened])
            #expect(clock.pendingSleepCount(for: DeviceTransferConstants.runIdleTimeout) == 0)
        }
    }

    @Test("An open channel that drops reports the connection lost")
    func droppedChannelReportsConnectionLost() async throws {
        let events = DeviceSyncTestEventRecorder<DeviceTransferRunEvent>()

        try await makeContext().run(onEvent: { events.record($0) }) { flow in
            let mock = try #require(flow as? MockDevicePeerConnectionFlow)
            await mock.sendState(.connected)
            _ = await events.waitForCount(1)
            await mock.sendState(.disconnected)
            _ = await events.waitForCount(2)
        }

        #expect(events.snapshot == [.channelOpened, .connectionLost])
    }

    @Test("Closing the channel of a finished run isn't reported as a lost connection")
    func finishedRunIsNotALostConnection() async throws {
        let events = DeviceSyncTestEventRecorder<DeviceTransferRunEvent>()

        try await makeContext().run(onEvent: { events.record($0) }) { flow in
            let mock = try #require(flow as? MockDevicePeerConnectionFlow)
            await mock.disconnectOnCancel()
            await mock.sendState(.connected)
            _ = await events.waitForCount(1)
        }

        #expect(events.snapshot == [.channelOpened])
    }
}

private extension DeviceTransferPeerContextTests {
    func makeContext(
        sessionDelegate: DeviceSyncPeerSessionDelegate = DeviceSyncPeerSessionDelegate(peerLogger: MockLogger()),
        failedConnectionsLimit: Int = DeviceTransferPeerContextSettings().failedConnectionsLimit
    ) -> DeviceTransferPeerContext {
        DeviceTransferPeerContext(
            components: components,
            sessionDelegate: sessionDelegate,
            rejections: rejections.stream,
            settings: DeviceTransferPeerContextSettings(
                failedConnectionsLimit: failedConnectionsLimit,
                connectionDiagnostic: diagnostic,
                clock: clock
            ),
            logger: MockLogger()
        )
    }

    /// Any envelope from the other phone, so the context knows it has answered.
    static func answerPeer(_ delegate: DeviceSyncPeerSessionDelegate) throws {
        try deliverReconnected(offerId: "answer", to: delegate)
    }

    static func deliverReconnected(offerId: String, to delegate: DeviceSyncPeerSessionDelegate) throws {
        let envelope = Chat.DeviceSyncSignalingEnvelope(offerId: offerId, message: .reconnected)
        try delegate.peerSession(
            MockDeviceSyncPeerSession(),
            didReceiveMessages: [envelope.scaleEncoded()],
            respondHandler: { _ in }
        )
    }
}

private final class TransferContextComponents: DeviceTransferPeerComponentMaking, @unchecked Sendable {
    private let lock = NSLock()
    private var flows: [MockDevicePeerConnectionFlow] = []
    private var latestTransport: MockDeviceSyncMessageTransport?
    private var latestSession: DeviceSyncSignalingSession?

    var flowCount: Int { lock.withLock { flows.count } }
    var transport: MockDeviceSyncMessageTransport? { lock.withLock { latestTransport } }
    var session: DeviceSyncSignalingSession? { lock.withLock { latestSession } }

    func makeSignalingSession(delegate: AnyPeerSessionDelegate<Data>) async throws -> DeviceSyncSignalingSession {
        let transport = MockDeviceSyncMessageTransport()
        try await transport.open(delegate: delegate)
        let session = DeviceSyncSignalingSession(transport: transport, role: .initiator, peerLogger: MockLogger())
        lock.withLock {
            latestTransport = transport
            latestSession = session
        }
        return session
    }

    func makeConnectionFlow(session _: DeviceSyncSignalingSession) -> any DevicePeerConnectionFlowing {
        let flow = MockDevicePeerConnectionFlow(startResult: .success(()))
        lock.withLock { flows.append(flow) }
        return flow
    }
}

private struct FailedAttemptError: Error {}

enum SilentPeerFailure {
    case timeout
    case disconnect

    var error: Error {
        switch self {
        case .timeout: TimeoutError()
        case .disconnect: DeviceTransferRunError.disconnected
        }
    }
}
