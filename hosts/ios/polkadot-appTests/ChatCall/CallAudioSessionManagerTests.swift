import AVFoundation
import Testing
@testable import polkadot_app

@Suite("Call audio ownership", .serialized)
@MainActor
struct CallAudioSessionManagerTests {
    private let manager = CallAudioSessionManager()

    @Test("A product call is refused during a chat call and allowed once the chat call is over")
    func chatCallThatWasNeverActivatedGivesAudioBack() throws {
        try manager.configureAudioSession(for: .audio)
        #expect(throws: CallAudioSessionManager.MediaAudioError.self) { try acquire(UUID()) }

        manager.endAudioSession()

        let owner = UUID()
        try acquire(owner)
        manager.releaseMedia(owner: owner)
    }

    @Test("Audio stays with a chat call until the system deactivates it")
    func activeChatCallKeepsAudio() throws {
        try manager.configureAudioSession(for: .audio)
        manager.setEnabled(true, for: .sharedInstance())
        manager.endAudioSession()
        #expect(throws: CallAudioSessionManager.MediaAudioError.self) { try acquire(UUID()) }

        manager.setEnabled(false, for: .sharedInstance())

        let owner = UUID()
        try acquire(owner)
        manager.releaseMedia(owner: owner)
    }

    @Test("A chat call ends the product call and takes its audio")
    func chatCallPreemptsProductCall() throws {
        let owner = UUID()
        var preemptions = 0
        try acquire(owner) {
            preemptions += 1
            manager.releaseMedia(owner: owner)
        }

        try manager.configureAudioSession(for: .audio)

        #expect(preemptions == 1)
        manager.endAudioSession()
    }
}

private extension CallAudioSessionManagerTests {
    func acquire(_ owner: UUID, preempted: @escaping @MainActor () -> Void = {}) throws {
        try manager.acquireMedia(owner: owner, microphone: false, speaker: false, preempted: preempted)
    }
}
