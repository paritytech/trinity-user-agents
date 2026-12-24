import Foundation
import TrUAPIHost

/// The quotes of one session: only the latest ask's list is shown.
struct FundingSessionQuotes {
    var request = FundingQuoteRequest()
    var shown: FundingQuoteList?
    var isAwaiting = false
    /// The session is handed to the latest ask's best quote once every
    /// provider answered.
    var startsWhenQuoted = false
    /// The core's id for the latest ask, once it returned it.
    var requestId: UInt64?
    /// The ask the core was last told to start the session on.
    var startedOn: UInt64?
    /// The user chose a provider and the core is selecting it.
    var selectsProvider = false
    /// The user closed the screens while the session was starting; it runs
    /// on, and its presentation is answered once the start settles.
    var screensClosed = false

    /// The user asked for the session to start, and it has not yet.
    var isStarting: Bool {
        startsWhenQuoted || selectsProvider
    }

    mutating func ask() -> (number: Int, shownId: UInt64?) {
        isAwaiting = true
        requestId = nil
        return (request.ask(), shown?.requestId)
    }

    mutating func drop() {
        request.drop()
        shown = nil
        isAwaiting = false
        requestId = nil
    }
}
