import AVFoundation

enum CallRingbackTone: String {
    case ansi
    case aus
    case cept
    case hongKong = "hk"
    case unitedKingdom = "uk"

    var fileURL: URL {
        URL(fileURLWithPath: "/System/Library/Audio/UISounds/nano/ringback_tone_\(rawValue).caf")
    }
}

@MainActor
protocol CallRingbackPlaying: AnyObject {
    func play()
    func stop()
}

@MainActor
final class CallRingbackPlayer {
    private let tone = CallRingbackTone.cept
    private let logger: LoggerProtocol

    private var player: AVAudioPlayer?

    init(logger: LoggerProtocol) {
        self.logger = logger
    }
}

extension CallRingbackPlayer: CallRingbackPlaying {
    func play() {
        guard player == nil else {
            return
        }

        let fileURL = tone.fileURL

        guard FileManager.default.fileExists(atPath: fileURL.path) else {
            logger.error("Ringback file missing: \(fileURL.path)")
            return
        }

        do {
            let tonePlayer = try AVAudioPlayer(contentsOf: fileURL)
            tonePlayer.numberOfLoops = -1

            guard tonePlayer.play() else {
                logger.error("Ringback playback refused")
                return
            }

            player = tonePlayer
        } catch {
            logger.error("Ringback player creation failed: \(error)")
        }
    }

    func stop() {
        player?.stop()
        player = nil
    }
}
