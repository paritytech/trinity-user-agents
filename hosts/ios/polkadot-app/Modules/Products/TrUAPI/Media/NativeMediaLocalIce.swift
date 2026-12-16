import Foundation
import WebRTC

/// Retry only peer construction: failures after a peer exists must still close that peer normally.
func makeNativeMediaPeerConnection(
    configuration: RTCConfiguration,
    create: (RTCConfiguration) throws -> RTCPeerConnection?
) throws -> RTCPeerConnection? {
    try Task.checkCancellation()
    do {
        if let connection = try create(configuration) { return connection }
    } catch {
        try Task.checkCancellation()
        guard !configuration.iceServers.isEmpty else { throw error }
    }
    try Task.checkCancellation()
    guard !configuration.iceServers.isEmpty else { return nil }
    configuration.iceServers = []
    return try create(configuration)
}

let nativeMediaIceGatheringDeadline: Duration = .seconds(1)
let nativeMediaLocalCandidateLimit = 256

/// Actor-confined. A description carries the gathered candidates; only candidates
/// absent from that snapshot may subsequently become individual V1 ICE messages.
/// Continual gathering has a per-description budget; optional excess is dropped.
struct NativeMediaLocalIce {
    private struct Key: Hashable {
        let mline: Int32
        let fields: [String]
    }

    private var active = true
    private var buffering = true
    private var pending: [RTCIceCandidate] = []
    private var advertised: Set<Key> = []
    private var ufrags: [Int32: String] = [:]

    mutating func begin() {
        active = true
        buffering = true
        pending.removeAll()
    }

    mutating func candidate(_ candidate: RTCIceCandidate) -> Bool {
        guard active else { return false }
        if buffering {
            if pending.count < nativeMediaLocalCandidateLimit { pending.append(candidate) }
            return false
        }
        guard advertised.count < nativeMediaLocalCandidateLimit else { return false }
        let fields = candidate.sdp.split(whereSeparator: \.isWhitespace)
        if let index = fields.firstIndex(of: "ufrag"), index + 1 < fields.count,
           let expected = ufrags[candidate.sdpMLineIndex], fields[index + 1] != expected {
            return false // Delayed callback from the generation replaced by a restart.
        }
        return advertised.insert(Self.key(candidate.sdpMLineIndex, fields)).inserted
    }

    mutating func publish(_ sdp: String) -> [RTCIceCandidate] {
        advertised.removeAll(keepingCapacity: true)
        ufrags.removeAll(keepingCapacity: true)
        var mline: Int32 = -1
        var sessionUfrag: String?
        for line in sdp.split(whereSeparator: \.isNewline) {
            if line.hasPrefix("m=") {
                mline += 1
                ufrags[mline] = sessionUfrag
            } else if line.hasPrefix("a=ice-ufrag:") {
                let ufrag = String(line.dropFirst("a=ice-ufrag:".count))
                if mline < 0 { sessionUfrag = ufrag } else { ufrags[mline] = ufrag }
            } else if mline >= 0, line.hasPrefix("a=candidate:"),
                      advertised.count < nativeMediaLocalCandidateLimit {
                advertised.insert(Self.key(mline, line.dropFirst(2).split(whereSeparator: \.isWhitespace)))
            }
        }
        buffering = false
        let candidates = pending
        pending = []
        return candidates.filter { candidate($0) }
    }

    mutating func cancel() {
        active = false
        pending.removeAll()
        advertised.removeAll()
        ufrags.removeAll()
    }

    private static func key(_ mline: Int32, _ fields: [Substring]) -> Key {
        // SDP and callback serializers differ in ufrag/generation/network
        // metadata. Credentials are checked separately; retain ICE identity.
        var identity = fields.prefix(8).map(String.init)
        var index = 8
        while index + 1 < fields.count {
            let name = fields[index]
            if name == "raddr" || name == "rport" || name == "tcptype" {
                identity.append(String(name))
                identity.append(String(fields[index + 1]))
            }
            index += 2
        }
        return Key(mline: mline, fields: identity)
    }
}
