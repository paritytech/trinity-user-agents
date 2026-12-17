import Foundation

/// A call a product runs through the host, reported to CallKit beside chat calls.
struct VoIPProductCall: Sendable {
    let uuid: UUID
    let name: String
    let didRequestEnd: @MainActor @Sendable () -> Void
    let didRequestMuted: @MainActor @Sendable (Bool) -> Void
    let didChangeAudioActivation: @MainActor @Sendable (Bool) -> Void
}
