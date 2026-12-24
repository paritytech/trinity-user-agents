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

    // Tuned on a device to match the loudness of a native call on the loudspeaker.
    private let loudspeakerGainDecibels: Float = 9

    private var engine: AVAudioEngine?
    private var playingOutputUID: String?
    private var routeChangeTask: Task<Void, Never>?

    init(logger: LoggerProtocol, audioSession: AVAudioSession = .sharedInstance()) {
        self.logger = logger
        self.audioSession = audioSession
    }
}

extension CallRingbackPlayer: CallRingbackPlaying {
    func play() {
        guard engine == nil else {
            return
        }

        startEngine()

        guard engine != nil else {
            return
        }

        observeRouteChanges()
    }

    func stop() {
        routeChangeTask?.cancel()
        routeChangeTask = nil
        stopEngine()
    }
}

private extension CallRingbackPlayer {
    var currentOutputUID: String? {
        audioSession.currentRoute.outputs.first?.uid
    }

    var currentGainDecibels: Float {
        audioSession.currentRoute.outputs.first?.portType == .builtInSpeaker ? loudspeakerGainDecibels : 0
    }

    func startEngine() {
        let fileURL = tone.fileURL

        guard FileManager.default.fileExists(atPath: fileURL.path) else {
            logger.error("Ringback file missing: \(fileURL.path)")
            return
        }

        do {
            let file = try AVAudioFile(forReading: fileURL)

            guard let buffer = AVAudioPCMBuffer(
                pcmFormat: file.processingFormat,
                frameCapacity: AVAudioFrameCount(file.length)
            ) else {
                logger.error("Ringback buffer creation failed")
                return
            }

            try file.read(into: buffer)

            let toneEngine = AVAudioEngine()
            let playerNode = AVAudioPlayerNode()
            let equalizer = AVAudioUnitEQ(numberOfBands: 0)
            equalizer.globalGain = currentGainDecibels

            toneEngine.attach(playerNode)
            toneEngine.attach(equalizer)
            toneEngine.connect(playerNode, to: equalizer, format: buffer.format)
            toneEngine.connect(equalizer, to: toneEngine.mainMixerNode, format: buffer.format)

            try toneEngine.start()
            playerNode.scheduleBuffer(buffer, at: nil, options: .loops)
            playerNode.play()

            engine = toneEngine
            playingOutputUID = currentOutputUID
        } catch {
            logger.error("Ringback playback failed: \(error)")
        }
    }

    func stopEngine() {
        engine?.stop()
        engine = nil
        playingOutputUID = nil
    }

    // Playback keeps the output it started on after a port override,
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
        guard engine != nil, currentOutputUID != playingOutputUID else {
            return
        }

        stopEngine()
        startEngine()
    }
}
