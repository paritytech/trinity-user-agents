import AsyncExtensions
import Foundation
import SubstrateSdk
import TrUAPIHost

/// What ``FundingService`` holds for the core and for whoever reads it.
/// Guarded by the service's lock.
struct FundingServiceState {
    struct PendingFrame {
        let entryId: String
        let answer: CheckedContinuation<FundingFrameOutcome, Never>
    }

    struct Presentation {
        let direction: FundingDirection
        let amount: Balance?
        let answer: CheckedContinuation<FundingPresentOutcome, Never>
    }

    var presentations: [String: Presentation] = [:]
    var frames: [FundingFrame.ID: PendingFrame] = [:]
    /// Sessions whose provider asked for a screen the app has not opened.
    var requestedFrames: Set<String> = []
    /// Those among them the reader of the events has not taken yet.
    var undeliveredFrameRequests: Set<String> = []
    /// Holds what nobody has read yet.
    let events = AsyncBufferedChannel<FundingEvent>()
    var quotes: [String: FundingSessionQuotes] = [:]
    var entryFollowers: [String: [UUID: AsyncStream<FundingEntry>.Continuation]] = [:]
    var listFollowers: [UUID: AsyncStream<[FundingEntry]>.Continuation] = [:]

    func send(_ event: FundingEvent) {
        events.send(event)
    }

    mutating func announceFrame(_ request: FundingFrameRequest) {
        requestedFrames.insert(request.entryId)
        undeliveredFrameRequests.insert(request.entryId)
        send(.frameRequested(request))
    }

    mutating func takeFrames(of entryId: String) -> [PendingFrame] {
        let ids = frames.filter { $0.value.entryId == entryId }.map(\.key)
        return ids.compactMap { frames.removeValue(forKey: $0) }
    }

    /// Whether `event`, sent some time ago, is still to be shown: not one answered since, or whose
    /// screens the user closed.
    mutating func deliver(_ event: FundingEvent) -> Bool {
        switch event {
        case let .presentationRequested(entry):
            return presentations[entry.id] != nil && quotes[entry.id]?.screensClosed != true
        case let .presentFrame(frame):
            return frames[frame.id] != nil
        case let .frameRequested(request):
            undeliveredFrameRequests.remove(request.entryId)
            return true
        case .frameClosed,
             .providerNotWorking:
            return true
        }
    }
}
