import AsyncExtensions
import Foundation
import SubstrateSdk
import TrUAPIHost

/// Everything the funding screens ask of the core, in one place. The core
/// owns every session: the screens follow a session's state, report what the
/// user picked, and leave every decision to the core.
///
/// Every screen's interactor uses the same instance.
protocol FundingServiceProtocol: AnyObject, Sendable {
    /// Every session the core holds, in flight and ended, newest first. Yields
    /// the current list first, then a new one on every change.
    func subscribeEntries() -> AnyAsyncSequence<[FundingEntry]>

    /// Session `entryId` as it changes, current state first. Ends once the
    /// session ended, or once the core dropped a session that never started.
    func subscribeEntryState(_ entryId: String) -> AnyAsyncSequence<FundingEntry>

    /// Opens a session from the host's side. Its screens are asked for
    /// through ``subscribeEvents()`` as `presentationRequested`. Answers the session's
    /// id once it started, or nil when the user left its screens first.
    @discardableResult
    func open(_ direction: FundingDirection, amount: Balance?) async throws -> String?

    /// Tells the core what the user picked, in order with the asks made
    /// after it. What it offers for it comes back on the session's state, as
    /// `.selecting(options)`.
    func select(_ selection: FundingSelection, for entryId: String)

    /// Asks every provider routing the reported selection to quote `amount`,
    /// or drops the quotes on screen when `amount` is nil. The quotes come
    /// back on the session's state, only for the latest ask.
    func quote(amount: Balance?, for entryId: String)

    /// Why `amount` cannot go ahead for the reported selection, given what a
    /// withdrawal can spend.
    func amountIssue(_ amount: Balance, spendable: Balance?, for entryId: String) -> FundingAmountIssue?

    /// Hands the session to `provider` on the quote on screen. With no
    /// provider, the core hands it to the latest ask's best quote once every
    /// provider answered, and the session's state says when it did.
    func start(_ entryId: String, provider: ProductId?) async throws

    /// The user went back from the quotes on the screen that started the
    /// session on its best quote: the core no longer starts it, and the
    /// session stays open.
    func stopStarting(_ entryId: String)

    /// The user closed the session's screens, which is not a cancel. One the
    /// user asked to start runs on: started, or still starting on the chosen
    /// provider or the core's best quote. Only one never asked to start is
    /// dropped.
    func leave(_ entryId: String)

    /// The user's cancel, in any state: the core decides what it does. One
    /// whose screens are up is dropped, and they are taken down.
    func cancel(_ entryId: String) async throws -> CancelOutcome

    /// Answers the provider's cancel offer: `terms` are the ones the user
    /// accepted, as shown, or nil to keep going.
    func answerCancelOffer(_ entryId: String, accepting terms: CancelTerms?) async throws -> CancelConfirmation

    /// The user was shown how session `entryId` ended.
    func acknowledge(_ entryId: String) async

    /// What the core asks of the app's screens, for the main tab bar. Each
    /// call is a new stream, and every open stream gets every event. A new
    /// one starts with the presentations and provider's screens still
    /// unanswered. Screens only asked for are in ``waitingFrames()``.
    func subscribeEvents() -> AnyAsyncSequence<FundingEvent>

    /// Lets the core present the screen `request` asked for, once the user
    /// is looking at its session or tapped the notice about it.
    func openProviderFrame(_ request: FundingFrameRequest)

    /// The screens providers asked for that the app has not opened, so their
    /// notices can be shown again after the screens were drawn anew. Leaves
    /// out those the latest ``subscribeEvents()`` stream delivers, so take that first.
    /// Waits for the runtime to be built.
    func waitingFrames() async -> [FundingFrameRequest]

    /// Answers the provider's screen `frame`, once it is gone.
    func answer(frame: FundingFrame.ID, with outcome: FundingFrameOutcome)

    /// The app's screens go away with the Dashboard session: leaves every
    /// session still being presented, as ``leave(_:)`` does, and answers
    /// every provider's screen as dismissed.
    func dismissScreens()
}

/// What the core asks of the app's screens.
enum FundingEvent: Sendable {
    /// Show the funding flow for this new session.
    case presentationRequested(FundingEntry)
    /// A provider wants to show one of its screens for a session. The app
    /// answers with ``FundingServiceProtocol/openProviderFrame(_:)`` at once
    /// when that session is on screen, or after the user tapped a notice.
    case frameRequested(FundingFrameRequest)
    /// Show the provider's screen the app opened; answered with
    /// ``FundingServiceProtocol/answer(frame:with:)``.
    case presentFrame(FundingFrame)
    /// The provider's screen for a session is done, or the core dropped the
    /// one it asked for: take it down, or its notice, and show the session in
    /// its place.
    case frameClosed(entryId: String)
    /// A provider's worker keeps crashing while the core restarts it.
    case providerNotWorking(ProductId)
}

/// A provider's ask to show one of its screens for session `entryId`.
struct FundingFrameRequest: Equatable, Sendable {
    let entryId: String
    let providerId: ProductId
}

/// A provider's screen the core is presenting.
struct FundingFrame: Equatable, Sendable, Identifiable {
    let id: UUID
    let entryId: String
    let providerId: ProductId
    let target: FundingFrameTarget
    /// The session waits on the user's own transfer, so the screen offers to
    /// say the funds were sent.
    let awaitsUserTransfer: Bool
}

/// Why the session could not be handed to the chosen provider.
enum FundingStartError: Error, Equatable {
    /// No quote from that provider is on screen.
    case noQuote
    /// The user left before the provider took the session.
    case left
    /// The provider would not take it; the session's failure says why when
    /// the core recorded one.
    case notSelected(FundingFailure?)
}
