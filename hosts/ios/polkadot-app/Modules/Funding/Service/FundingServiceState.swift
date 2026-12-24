import Foundation
import SubstrateSdk
import TrUAPIHost

/// What ``FundingService`` holds for the core and for whoever reads it.
/// Guarded by the service's lock.
struct FundingServiceState {
    struct PendingFrame {
        let frame: FundingFrame
        let answer: CheckedContinuation<FundingFrameOutcome, Never>
    }

    struct Presentation {
        let direction: FundingDirection
        let amount: Balance?
        let answer: CheckedContinuation<FundingPresentOutcome, Never>
        /// The session as the app was asked to present it, once it was asked.
        var requested: FundingEntry?
    }

    var presentations: [String: Presentation] = [:]
    var frames: [FundingFrame.ID: PendingFrame] = [:]
    /// Sessions whose provider asked for a screen the app has not opened.
    var requestedFrames: Set<String> = []
    /// Those the latest events stream already delivers.
    var announcedFrames: Set<String> = []
    /// Providers whose worker crashed while nobody read the events.
    var unreportedCrashes: [ProductId] = []
    var eventFollowers: [UUID: AsyncStream<FundingEvent>.Continuation] = [:]
    var quotes: [String: FundingSessionQuotes] = [:]
    var entryFollowers: [String: [UUID: AsyncStream<FundingEntry>.Continuation]] = [:]
    var listFollowers: [UUID: AsyncStream<[FundingEntry]>.Continuation] = [:]

    func send(_ event: FundingEvent) {
        for follower in eventFollowers.values {
            follower.yield(event)
        }
    }

    /// Asks the app to present `entry`, unless its presentation was answered
    /// while the entry was read.
    mutating func requestPresentation(_ entry: FundingEntry) {
        guard presentations[entry.id] != nil else { return }

        presentations[entry.id]?.requested = entry
        send(.presentationRequested(entry))
    }

    mutating func announceFrame(_ request: FundingFrameRequest) {
        requestedFrames.insert(request.entryId)
        announcedFrames.insert(request.entryId)
        send(.frameRequested(request))
    }

    mutating func takeFrames(of entryId: String) -> [PendingFrame] {
        let ids = frames.filter { $0.value.frame.entryId == entryId }.map(\.key)
        return ids.compactMap { frames.removeValue(forKey: $0) }
    }

    mutating func reportCrash(of productId: ProductId) {
        if eventFollowers.isEmpty, !unreportedCrashes.contains(productId) {
            unreportedCrashes.append(productId)
        }
        send(.providerNotWorking(productId))
    }

    /// What a new reader of the events has to show. A session whose screens
    /// the user closed while it was starting is not shown again.
    mutating func takeWaitingEvents() -> [FundingEvent] {
        defer { unreportedCrashes.removeAll() }
        let entries = presentations.values.compactMap(\.requested)
            .filter { quotes[$0.id]?.screensClosed != true }
        return entries.map { .presentationRequested($0) }
            + frames.values.map { .presentFrame($0.frame) }
            + unreportedCrashes.map { .providerNotWorking($0) }
    }
}
