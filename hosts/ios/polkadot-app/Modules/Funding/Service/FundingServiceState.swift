import AsyncExtensions
import Foundation
import SubstrateSdk
import TrUAPIHost

/// What ``FundingService`` holds for the core and for whoever reads it.
/// Guarded by the service's lock.
struct FundingServiceState {
    struct PendingScreen {
        let entryId: String
        let answer: CheckedContinuation<FundingFrameOutcome, Never>
    }

    struct Presentation {
        let direction: FundingDirection
        let amount: Balance?
        let answer: CheckedContinuation<FundingPresentOutcome, Never>
    }

    var presentations: [String: Presentation] = [:]
    var screens: [FundingProviderScreen.ID: PendingScreen] = [:]
    /// Sessions whose provider asked for a screen the app has not opened.
    var requestedScreens: Set<String> = []
    /// Those among them the reader of the events has not taken yet.
    var undeliveredScreenRequests: Set<String> = []
    /// Holds what nobody has read yet.
    let events = AsyncBufferedChannel<FundingEvent>()
    var quotes: [String: FundingSessionQuotes] = [:]
    var entryFollowers: [String: [UUID: AsyncStream<FundingEntry>.Continuation]] = [:]
    var listFollowers: [UUID: AsyncStream<[FundingEntry]>.Continuation] = [:]

    func send(_ event: FundingEvent) {
        events.send(event)
    }

    mutating func announceScreenRequest(_ request: FundingProviderScreenRequest) {
        requestedScreens.insert(request.entryId)
        undeliveredScreenRequests.insert(request.entryId)
        send(.providerScreenRequested(request))
    }

    mutating func takeScreens(of entryId: String) -> [PendingScreen] {
        let ids = screens.filter { $0.value.entryId == entryId }.map(\.key)
        return ids.compactMap { screens.removeValue(forKey: $0) }
    }

    /// Whether `event`, sent some time ago, is still to be shown: not one answered since, or whose
    /// screens the user closed.
    mutating func deliver(_ event: FundingEvent) -> Bool {
        switch event {
        case let .presentationRequested(entry):
            return presentations[entry.id] != nil && quotes[entry.id]?.screensClosed != true
        case let .presentProviderScreen(screen):
            return screens[screen.id] != nil
        case let .providerScreenRequested(request):
            undeliveredScreenRequests.remove(request.entryId)
            return true
        case .providerScreenClosed,
             .providerNotWorking:
            return true
        }
    }
}
