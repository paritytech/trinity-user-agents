@testable import polkadot_app
import Testing

@MainActor
struct CallRingbackControllerTests {
    @Test(
        "Caller hears Ringback once the audio session activates",
        arguments: [CallEngineState.contacting, .waiting]
    )
    func playsOnActivation(state: CallEngineState) {
        let player = CallRingbackPlayerSpy()
        let sut = CallRingbackController(role: .initiator, player: player)

        sut.didUpdateCallState(state)
        #expect(player.playCount == 0)

        sut.didChangeAudioSessionActive(true)
        #expect(player.playCount == 1)
    }

    @Test(
        "Ringback starts when the call state follows activation",
        arguments: [CallEngineState.contacting, .waiting]
    )
    func playsWhenStateFollowsActivation(state: CallEngineState) {
        let player = CallRingbackPlayerSpy()
        let sut = CallRingbackController(role: .initiator, player: player)

        sut.didChangeAudioSessionActive(true)
        #expect(player.playCount == 0)

        sut.didUpdateCallState(state)
        #expect(player.playCount == 1)
    }

    @Test(
        "Callee never hears Ringback",
        arguments: [
            CallEngineState.contacting,
            .waiting,
            .connecting,
            .connected,
            .disconnected,
            .failed
        ]
    )
    func calleeNeverPlays(state: CallEngineState) {
        let player = CallRingbackPlayerSpy()
        let sut = CallRingbackController(role: .acceptor, player: player)

        sut.didChangeAudioSessionActive(true)
        sut.didUpdateCallState(state)

        #expect(player.playCount == 0)
        #expect(player.stopCount == 0)
    }

    @Test("Ringback stops", arguments: StopTrigger.allCases)
    func stops(on trigger: StopTrigger) {
        let player = CallRingbackPlayerSpy()
        let sut = makePlayingSut(player: player)

        trigger.apply(to: sut)

        #expect(player.playCount == 1)
        #expect(player.stopCount == 1)
    }

    @Test("Repeated connecting stops Ringback once")
    func repeatedConnectingStopsOnce() {
        let player = CallRingbackPlayerSpy()
        let sut = makePlayingSut(player: player)

        sut.didUpdateCallState(.connecting)
        sut.didUpdateCallState(.connecting)

        #expect(player.stopCount == 1)
    }

    @Test("Repeated ringing states play Ringback once")
    func repeatedRingingStatesPlayOnce() {
        let player = CallRingbackPlayerSpy()
        let sut = makePlayingSut(player: player)

        sut.didUpdateCallState(.contacting)
        sut.didUpdateCallState(.waiting)
        sut.didUpdateCallState(.waiting)
        sut.didChangeAudioSessionActive(true)

        #expect(player.playCount == 1)
        #expect(player.stopCount == 0)
    }

    @Test("Ringback does not restart after a local end")
    func staysSilentAfterLocalEnd() {
        let player = CallRingbackPlayerSpy()
        let sut = makePlayingSut(player: player)

        sut.didEndCallLocally()
        sut.didUpdateCallState(.waiting)
        sut.didChangeAudioSessionActive(true)

        #expect(player.playCount == 1)
        #expect(player.stopCount == 1)
    }
}

extension CallRingbackControllerTests {
    enum StopTrigger: CaseIterable {
        case connecting
        case connected
        case failed
        case disconnected
        case localEnd
        case deactivation

        @MainActor
        func apply(to controller: CallRingbackControlling) {
            switch self {
            case .connecting:
                controller.didUpdateCallState(.connecting)
            case .connected:
                controller.didUpdateCallState(.connected)
            case .failed:
                controller.didUpdateCallState(.failed)
            case .disconnected:
                controller.didUpdateCallState(.disconnected)
            case .localEnd:
                controller.didEndCallLocally()
            case .deactivation:
                controller.didChangeAudioSessionActive(false)
            }
        }
    }
}

private extension CallRingbackControllerTests {
    func makePlayingSut(player: CallRingbackPlayerSpy) -> CallRingbackController {
        let sut = CallRingbackController(role: .initiator, player: player)
        sut.didUpdateCallState(.contacting)
        sut.didChangeAudioSessionActive(true)
        return sut
    }
}
