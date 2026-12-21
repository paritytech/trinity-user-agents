import enum TrUAPIHost.HonourAction
import enum TrUAPIHost.HonourNotice
import enum TrUAPIHost.HonourVoteRemoval
import enum TrUAPIHost.HonourSheet
import struct TrUAPIHost.ProductId
import Foundation_iOS
import PolkadotUI
import Products
import UIKit
import UIKitExt

@MainActor
enum TrUAPIActionPromptViewFactory {
    static func createView(context: TrUAPIActionConfirmationContext) -> ControllerBackedProtocol {
        let view = TitleDetailsSheetViewFactory.createView(
            from: makeViewModel(for: context),
            styler: ProductPromptStyler(),
            allowsSwipeDown: false
        )
        BottomSheetViewFacade.setupBottomSheet(from: view.controller)
        return view
    }

    static func makeViewModel(for context: TrUAPIActionConfirmationContext) -> TitleDetailsSheetViewModel {
        let title: String
        let body: String
        let iconName: String
        var isNotice = false
        switch context.request {
        case let .productSubtree(productId):
            title = String(localized: .Products.actionProductSubtreeTitle)
            body = String(localized: .Products.actionProductSubtreeBody(productId: productId.rawValue))
            iconName = "person.crop.circle"
        case let .nftPurseDrain(productId, fromPurse, ownerProductId, itemCount, destination):
            title = String(localized: .Products.actionNftPurseDrainTitle)
            body = makeNftPurseDrainBody(
                productId: productId,
                fromPurse: fromPurse,
                owner: ownerProductId?.rawValue ?? String(localized: .Products.actionNftPurseDrainOwnerYou),
                itemCount: itemCount,
                destination: destination
            )
            iconName = "square.stack.3d.up"
        case let .statementSlotReplacement(productId, holder):
            title = String(localized: .Products.actionStatementSlotReplacementTitle)
            body = String(localized: .Products.actionStatementSlotReplacementBody(
                productId: productId.rawValue,
                holder: makeSlotHolderName(holder)
            ))
            iconName = "arrow.left.arrow.right"
        case let .honour(productId, subject, action, sheet):
            title = action.promptTitle
            body = action.requestLine(productId: productId.rawValue, subject: subject) + "\n\n" + sheet.stateLine
            iconName = action.promptIconName
            if case .notice = sheet { isNotice = true }
        }

        let icon = UIImage(systemName: iconName, withConfiguration: UIImage.SymbolConfiguration(
            pointSize: 60, weight: .regular
        ))?.withTintColor(.fgPrimary, renderingMode: .alwaysOriginal)
        let mainTitle = isNotice ? String(localized: .Common.close) : String(localized: .Common.confirm)

        return TitleDetailsSheetViewModel(
            graphics: icon,
            title: LocalizableResource { _ in title },
            message: LocalizableResource { _ in .normal(body) },
            mainAction: MessageSheetAction(
                title: LocalizableResource { _ in mainTitle },
                // Closing a notice answers true, since the core returns the notice's reason to the product only then.
                handler: { context.deliver(true) }
            ),
            secondaryAction: isNotice
                ? nil
                : MessageSheetAction(
                    title: LocalizableResource { _ in String(localized: .Common.reject) },
                    handler: { context.deliver(false) }
                )
        )
    }

    private static func makeSlotHolderName(_ holder: StatementSlotOccupant) -> String {
        switch holder {
        case let .product(productId): productId.rawValue
        case .wallet: String(localized: .Products.actionStatementSlotReplacementHolderWallet)
        case let .trackedAccount(label): label
        case .unknown: String(localized: .Products.actionStatementSlotReplacementHolderUnknown)
        }
    }

    private static func makeNftPurseDrainBody(
        productId: ProductId,
        fromPurse: UInt32,
        owner: String,
        itemCount: UInt32,
        destination: NftPurseDrainTarget
    ) -> String {
        switch destination {
        case let .purse(toPurse):
            String(localized: .Products.actionNftPurseDrainToPurseBody(
                productId: productId.rawValue,
                itemCount: String(itemCount),
                fromPurse: String(fromPurse),
                owner: owner,
                toPurse: String(toPurse)
            ))
        case let .key(hex):
            String(localized: .Products.actionNftPurseDrainToKeyBody(
                productId: productId.rawValue,
                itemCount: String(itemCount),
                fromPurse: String(fromPurse),
                owner: owner,
                key: hex
            ))
        case .cheque:
            String(localized: .Products.actionNftPurseDrainToChequeBody(
                productId: productId.rawValue,
                itemCount: String(itemCount),
                fromPurse: String(fromPurse),
                owner: owner
            ))
        case .refund:
            String(localized: .Products.actionNftPurseDrainToRefundBody(
                productId: productId.rawValue,
                itemCount: String(itemCount),
                fromPurse: String(fromPurse),
                owner: owner
            ))
        }
    }
}

private extension HonourAction {
    var promptTitle: String {
        switch self {
        case .vote: String(localized: .Products.actionHonourVoteTitle)
        case .clear: String(localized: .Products.actionHonourClearTitle)
        }
    }

    var promptIconName: String {
        switch self {
        case .vote(.up): "hand.thumbsup"
        case .vote(.down): "hand.thumbsdown"
        case .clear: "hand.raised.slash"
        }
    }

    func requestLine(productId: String, subject: String) -> String {
        switch self {
        case .vote(.up):
            String(localized: .Products.actionHonourVoteUpBody(productId: productId, subject: subject))
        case .vote(.down):
            String(localized: .Products.actionHonourVoteDownBody(productId: productId, subject: subject))
        case .clear:
            String(localized: .Products.actionHonourClearBody(productId: productId, subject: subject))
        }
    }
}

private extension HonourSheet {
    var stateLine: String {
        switch self {
        case .confirm(nil): String(localized: .Products.actionHonourStateNew)
        case let .confirm(removal?): removal.confirmLine
        case let .notice(reason): reason.noticeLine
        }
    }
}

private extension HonourVoteRemoval {
    var confirmLine: String {
        switch self {
        case let .sameSubject(.up, voteTime):
            String(localized: .Products.actionHonourStateRemoveThisUp(date: formatDate(voteTime)))
        case let .sameSubject(.down, voteTime):
            String(localized: .Products.actionHonourStateRemoveThisDown(date: formatDate(voteTime)))
        case let .otherSubject(.up, voteTime):
            String(localized: .Products.actionHonourStateRemoveOtherUp(date: formatDate(voteTime)))
        case let .otherSubject(.down, voteTime):
            String(localized: .Products.actionHonourStateRemoveOtherDown(date: formatDate(voteTime)))
        }
    }
}

private extension HonourNotice {
    var noticeLine: String {
        switch self {
        case .alreadyVoted: String(localized: .Products.actionHonourStateAlready)
        case let .changeTooSoon(availableAt):
            String(localized: .Products.actionHonourStateChangeTooSoon(date: formatDate(availableAt)))
        case let .noPointAvailable(availableAt):
            String(localized: .Products.actionHonourStateNoPoint(date: formatDate(availableAt)))
        case .notVoted: String(localized: .Products.actionHonourStateNotVoted)
        case let .clearTooSoon(availableAt):
            String(localized: .Products.actionHonourStateClearTooSoon(date: formatDate(availableAt)))
        case .inProgress: String(localized: .Products.actionHonourStateInProgress)
        case .notEligible: String(localized: .Products.actionHonourStateNotEligible)
        }
    }
}

private func formatDate(_ seconds: UInt64) -> String {
    Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .abbreviated, time: .shortened)
}
