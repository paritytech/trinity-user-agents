import struct TrUAPIHost.ProductId
import Foundation
import Products

enum TrUAPIActionConfirmationRequest: Equatable, Sendable {
    case productSubtree(productId: ProductId)
    /// Move NFT items out of a purse the product does not own. A nil owner
    /// is the user's own account.
    case nftPurseDrain(
        productId: ProductId,
        fromPurse: UInt32,
        ownerProductId: ProductId?,
        itemCount: UInt32,
        destination: NftPurseDrainTarget
    )
    /// Cast or clear the user's Honour vote, or state why it is not
    /// submitted.
    case honour(
        productId: ProductId,
        subject: String,
        action: HonourActionState,
        sheet: HonourSheetState
    )
}

/// What a Honour request does.
enum HonourActionState: Equatable, Sendable {
    case vote(isUp: Bool)
    case clear
}

/// What a Honour sheet asks or states. Times are seconds since the Unix
/// epoch.
enum HonourSheetState: Equatable, Sendable {
    case newVote
    /// The request removes the user's vote: on this subject for a change of
    /// direction or a clear, or on another subject whose point a new vote
    /// moves.
    case removeVote(isUp: Bool, votedAt: UInt64)
    case alreadyVoted
    case changeTooSoon(availableAt: UInt64)
    case noPointAvailable(availableAt: UInt64)
    case notVoted
    case clearTooSoon(availableAt: UInt64)
    case inProgress
    case notEligible

    /// The core ignores the answer to a notice, so its sheet has only a close
    /// button.
    var isNotice: Bool {
        switch self {
        case .newVote, .removeVote: false
        case .alreadyVoted, .changeTooSoon, .noPointAvailable, .notVoted, .clearTooSoon, .inProgress,
             .notEligible: true
        }
    }
}

/// Where drained NFT items go.
enum NftPurseDrainTarget: Equatable, Sendable {
    /// Fresh keys of this purse.
    case purse(UInt32)
    /// A key outside every purse, as hex.
    case key(hex: String)
    /// A cheque the product hands to another user.
    case cheque
    /// The keys of a deposited cheque, back to its sender.
    case refund
}

@MainActor
final class TrUAPIActionConfirmationContext {
    nonisolated let request: TrUAPIActionConfirmationRequest

    private var continuation: CheckedContinuation<Bool, Never>?

    init(request: TrUAPIActionConfirmationRequest) {
        self.request = request
    }

    deinit {
        continuation?.resume(returning: false)
    }

    func setContinuation(_ continuation: CheckedContinuation<Bool, Never>) {
        self.continuation = continuation
    }

    func deliver(_ approved: Bool) {
        continuation?.resume(returning: approved)
        continuation = nil
    }
}
