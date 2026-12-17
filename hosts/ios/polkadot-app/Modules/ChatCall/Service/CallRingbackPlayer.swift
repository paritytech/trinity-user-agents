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
    private let audioSession: AVAudioSession

    private var player: AVAudioPlayer?
    private var playingOutputUID: String?
    private var routeChangeTask: Task<Void, Never>?

    init(logger: LoggerProtocol, audioSession: AVAudioSession = .sharedInstance()) {
        self.logger = logger
        self.audioSession = audioSession
    }
}

extension CallRingbackPlayer: CallRingbackPlaying {
    func play() {
        guard player == nil else {
            return
        }

        startPlayer()

        guard player != nil else {
            return
        }

        observeRouteChanges()
    }

    func stop() {
        routeChangeTask?.cancel()
        routeChangeTask = nil
        player?.stop()
        player = nil
        playingOutputUID = nil
    }
}

private extension CallRingbackPlayer {
    var currentOutputUID: String? {
        audioSession.currentRoute.outputs.first?.uid
    }

    func startPlayer() {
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
            playingOutputUID = currentOutputUID
        } catch {
            logger.error("Ringback player creation failed: \(error)")
        }
    }

    // A playing AVAudioPlayer keeps the output it started on after a port override,
    // so Ringback restarts on the new route.
    func observeRouteChanges() {
        let routeChanges = NotificationCenter.default.notifications(
            named: AVAudioSession.routeChangeNotification
        )

        routeChangeTask = Task { [weak self] in
            for await _ in routeChanges {
                self?.restartIfOutputChanged()
            }
        }
    }

    func restartIfOutputChanged() {
        guard let player, currentOutputUID != playingOutputUID else {
            return
        }

        player.stop()
        self.player = nil
        startPlayer()
    }
}
