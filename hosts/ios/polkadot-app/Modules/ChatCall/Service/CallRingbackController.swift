import Foundation

@MainActor
protocol CallRingbackControlling: AnyObject {
    func didUpdateCallState(_ state: CallEngineState)
    func didChangeAudioSessionActive(_ isActive: Bool)
    func didEndCallLocally()
}

/// Plays Ringback for the caller while the call is placed or rings and CallKit has activated the audio session.
@MainActor
final class CallRingbackController {
    private let role: CallRole
    private let player: CallRingbackPlaying

    private var callState: CallEngineState?
    private var isAudioSessionActive = false
    private var isEnded = false
    private var isPlaying = false

    init(role: CallRole, player: CallRingbackPlaying) {
        self.role = role
        self.player = player
    }
}

extension CallRingbackController: CallRingbackControlling {
    func didUpdateCallState(_ state: CallEngineState) {
        callState = state
        refreshPlayback()
    }

    func didChangeAudioSessionActive(_ isActive: Bool) {
        isAudioSessionActive = isActive
        refreshPlayback()
    }

    func didEndCallLocally() {
        isEnded = true
        refreshPlayback()
    }
}

private extension CallRingbackController {
    var isRingbackWanted: Bool {
        guard role == .initiator, !isEnded else {
            return false
        }

        return callState == .contacting || callState == .waiting
    }

    func refreshPlayback() {
        let shouldPlay = isRingbackWanted && isAudioSessionActive

        guard shouldPlay != isPlaying else {
            return
        }

        isPlaying = shouldPlay

        if shouldPlay {
            player.play()
        } else {
            player.stop()
        }
    }
}
