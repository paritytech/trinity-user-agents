import Foundation
import SubstrateSdk
import TrUAPIHost

/// One funding session as the screens draw it: what the core holds for it,
/// and the quotes for the latest ask made on it.
struct FundingEntry: Equatable, Sendable {
    enum Phase: Equatable, Sendable {
        /// Not handed to a provider yet: what the core offers for the
        /// reported selection.
        case selecting(FundingOptions?)
        /// Handed to a provider and in flight.
        case running
        /// Over.
        case ended
    }

    /// The session's intent.
    let id: String
    let direction: FundingDirection
    let amount: Balance?
    let openedAtMs: UInt64
    let session: FundingSession?
    let progress: FundingProgress?
    /// How an ended session went, from the core's history.
    let summary: FundingSessionSummary?
    /// The core's list for the latest ask; nil while none answers it.
    let quotes: FundingQuoteList?
    /// An ask waits for its first list.
    let isQuoting: Bool
    let phase: Phase
}

extension FundingEntry {
    init(
        id: String,
        direction: FundingDirection,
        amount: Balance?,
        session: FundingSession?,
        progress: FundingProgress?,
        summary: FundingSessionSummary?,
        options: FundingOptions?,
        quotes: FundingQuoteList?,
        isQuoting: Bool
    ) {
        self.id = id
        self.direction = session?.direction ?? summary?.direction ?? direction
        self.amount = Balance(units: session?.amount ?? summary?.amount) ?? amount
        openedAtMs = session?.openedAtMs ?? summary?.openedAtMs ?? 0
        self.session = session
        self.progress = progress
        self.summary = summary
        self.quotes = quotes
        self.isQuoting = isQuoting
        phase = Self.phase(session: session, summary: summary, options: options)
    }

    /// The core's offer for the reported selection, while the session is
    /// being set up.
    var options: FundingOptions? {
        guard case let .selecting(options) = phase else { return nil }
        return options
    }

    var hasStarted: Bool {
        phase != .selecting(options)
    }

    var hasEnded: Bool {
        phase == .ended
    }
}

// MARK: - Session

extension FundingEntry {
    /// Why the session ended, once it has failed.
    var failure: FundingFailure? {
        guard case let .failed(reason, _) = session?.stage else { return nil }
        return reason
    }

    /// The session once it has ended, as its ended screen draws it.
    var ended: FundingEndedSession? {
        summary.flatMap { FundingEndedSession(summary: $0, session: session, progress: progress) }
    }

    /// Whether the session got to `step`.
    func hasReached(_ step: FundingStep) -> Bool {
        progress?.steps.contains { $0.step == step && $0.reachedAtMs != nil } ?? false
    }

    /// A bank or crypto top-up whose payment the provider has not seen:
    /// cancelling ends it outright, and money sent anyway still arrives.
    func isUnpaidTopUp(rail: FundingRail) -> Bool {
        direction == .in && (session?.choice?.rail ?? rail) != .card && !hasReached(.received)
    }

    /// The provider's terms for cancelling, while it waits for the user.
    var cancelOffer: (fee: Balance, refund: Balance)? {
        guard case let .cancelOffered(fee, refund) = progress?.status,
              let fee = Balance(units: fee),
              let refund = Balance(units: refund)
        else { return nil }
        return (fee, refund)
    }

    /// Whether the core lets the user cancel the started session now.
    var canRequestCancel: Bool {
        hasStarted && (progress?.cancel ?? .unavailable) != .unavailable
    }

    /// The cancel action's title for what the core offers.
    var cancelTitle: String {
        progress?.cancel.title ?? String(localized: .Common.cancel)
    }
}

private extension FundingEntry {
    static func phase(
        session: FundingSession?,
        summary: FundingSessionSummary?,
        options: FundingOptions?
    ) -> Phase {
        guard let session else {
            return summary == nil ? .selecting(options) : .ended
        }
        guard session.stage.isOpen else { return .ended }
        return session.providerId == nil ? .selecting(options) : .running
    }
}

extension FundingEntry {
    /// A session the core handed over this run.
    init(held item: FundingBookEntry, summary: FundingSessionSummary?) {
        self.init(
            id: item.session.intent,
            direction: item.session.direction,
            amount: Balance(units: item.session.amount),
            session: item.session,
            progress: item.progress,
            summary: summary,
            options: nil,
            quotes: nil,
            isQuoting: false
        )
    }

    /// An ended session from the core's history.
    init(past summary: FundingSessionSummary) {
        self.init(
            id: summary.intent,
            direction: summary.direction,
            amount: Balance(units: summary.amount),
            session: nil,
            progress: nil,
            summary: summary,
            options: nil,
            quotes: nil,
            isQuoting: false
        )
    }
}
