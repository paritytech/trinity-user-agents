import Foundation
import WebRTC
import StructuredConcurrency

enum DataChannelReliability: Equatable, Sendable {
    /// Best effort skips a message once its retransmissions run out, which, for example, a file stream can't survive.
    case bestEffort(maxRetransmits: Int32)
    /// Used for reliable tranmission of large data, for example, files
    case reliable

    var maxRetransmits: Int32? {
        switch self {
        case let .bestEffort(maxRetransmits): maxRetransmits
        case .reliable: nil
        }
    }
}

protocol WebRTCConfigMaking: Sendable {
    func makeConnectionConfiguration() async throws -> RTCConfiguration
    func makeDataChannelConfiguration(_ reliability: DataChannelReliability) -> RTCDataChannelConfiguration
}

final class WebRTCConfigFactory: WebRTCConfigMaking {
    private let turnService: TURNCredentialsProviding
    private let iceCandidatePoolSize: Int32
    private let allowsDirectFallback: Bool
    private let fallbackStunUrls: [String]
    private let clock: any Clock<Duration>

    init(
        turnService: TURNCredentialsProviding,
        iceCandidatePoolSize: Int32 = 8,
        allowsDirectFallback: Bool = false,
        fallbackStunUrls: [String] = [],
        clock: any Clock<Duration> = ContinuousClock()
    ) {
        self.turnService = turnService
        self.iceCandidatePoolSize = iceCandidatePoolSize
        self.allowsDirectFallback = allowsDirectFallback
        self.fallbackStunUrls = fallbackStunUrls
        self.clock = clock
    }

    func makeConnectionConfiguration() async throws -> RTCConfiguration {
        try Task.checkCancellation()
        let credentials: TURNCredentials?
        do {
            if allowsDirectFallback {
                credentials = try await issueOptionalCredentials()
            } else {
                credentials = try await turnService.issueCredentials()
            }
        } catch {
            try Task.checkCancellation()
            guard allowsDirectFallback else { throw error }
            credentials = nil
        }
        try Task.checkCancellation()

        let configuration = RTCConfiguration()
        configuration.iceServers = credentials.map { makeIceServers(from: $0) } ?? []
        if configuration.iceServers.isEmpty, !fallbackStunUrls.isEmpty {
            configuration.iceServers = [RTCIceServer(urlStrings: fallbackStunUrls)]
        }
        configuration.sdpSemantics = .unifiedPlan
        if allowsDirectFallback {
            configuration.bundlePolicy = .maxBundle
            configuration.rtcpMuxPolicy = .require
        }
        configuration.iceCandidatePoolSize = iceCandidatePoolSize
        configuration.iceTransportPolicy = .all
        // recommended by WebRTC team to avoid complexity explosion
        configuration.maxIPv6Networks = 1

        return configuration
    }

    func makeDataChannelConfiguration(_ reliability: DataChannelReliability) -> RTCDataChannelConfiguration {
        let dataChannelConfig = RTCDataChannelConfiguration()
        dataChannelConfig.isOrdered = true
        dataChannelConfig.isNegotiated = false

        if let maxRetransmits = reliability.maxRetransmits {
            dataChannelConfig.maxRetransmits = maxRetransmits
        }

        return dataChannelConfig
    }
}

private extension WebRTCConfigFactory {
    /// A task group waits for cancelled children, so it cannot bound an uncooperative provider.
    /// The stream races completion against the deadline without waiting for the losing task.
    func issueOptionalCredentials() async throws -> TURNCredentials {
        let (stream, continuation) = AsyncThrowingStream<TURNCredentials, Error>.makeStream()
        let provider = Task { [turnService] in
            do {
                try await continuation.yield(turnService.issueCredentials())
                continuation.finish()
            } catch {
                continuation.finish(throwing: error)
            }
        }
        let deadline = Task { [clock] in
            do {
                // Leave time for peer construction inside the core's five-second deadline.
                try await clock.sleep(for: .seconds(2))
                continuation.finish(throwing: TimeoutError())
            } catch {
                // Completion or outer cancellation has already ended the race.
            }
        }
        defer {
            // A Media deadline leaves the provider's bounded request warming its shared cache.
            if Task.isCancelled { provider.cancel() }
            deadline.cancel()
        }
        var iterator = stream.makeAsyncIterator()
        guard let credentials = try await iterator.next() else {
            try Task.checkCancellation()
            throw TimeoutError()
        }
        return credentials
    }

    func makeIceServers(from credentials: TURNCredentials) -> [RTCIceServer] {
        var result: [RTCIceServer] = []

        if !credentials.stunUrls.isEmpty {
            result.append(RTCIceServer(urlStrings: credentials.stunUrls))
        }

        if !credentials.turnUrls.isEmpty {
            result.append(
                RTCIceServer(
                    urlStrings: credentials.turnUrls,
                    username: credentials.username,
                    credential: credentials.password
                )
            )
        }

        return result
    }
}
