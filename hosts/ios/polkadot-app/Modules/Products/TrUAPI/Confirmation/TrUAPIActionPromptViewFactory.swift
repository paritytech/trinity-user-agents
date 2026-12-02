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
        case let .honour(productId, subject, action, sheet):
            let request: String
            switch action {
            case let .vote(isUp):
                title = String(localized: .Products.actionHonourVoteTitle)
                let product = productId.rawValue
                if isUp {
                    request = String(localized: .Products.actionHonourVoteUpBody(productId: product, subject: subject))
                    iconName = "hand.thumbsup"
                } else {
                    request = String(
                        localized: .Products.actionHonourVoteDownBody(productId: product, subject: subject)
                    )
                    iconName = "hand.thumbsdown"
                }
            case .clear:
                title = String(localized: .Products.actionHonourClearTitle)
                request = String(
                    localized: .Products.actionHonourClearBody(productId: productId.rawValue, subject: subject)
                )
                iconName = "hand.raised.slash"
            }
            body = request + "\n\n" + makeHonourStateLine(sheet)
            isNotice = sheet.isNotice
        }

        let icon = UIImage(systemName: iconName, withConfiguration: UIImage.SymbolConfiguration(
            pointSize: 60, weight: .regular
        ))?.withTintColor(.fgPrimary, renderingMode: .alwaysOriginal)

        return TitleDetailsSheetViewModel(
            graphics: icon,
            title: LocalizableResource { _ in title },
            message: LocalizableResource { _ in .normal(body) },
            mainAction: isNotice
                ? MessageSheetAction(
                    title: LocalizableResource { _ in String(localized: .Common.close) },
                    handler: { context.deliver(false) }
                )
                : MessageSheetAction(
                    title: LocalizableResource { _ in String(localized: .Common.confirm) },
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

    private static func makeHonourStateLine(_ state: HonourSheetState) -> String {
        let date = { (seconds: UInt64) in
            Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .abbreviated, time: .shortened)
        }
        return switch state {
        case .newVote: String(localized: .Products.actionHonourVoteStateNew)
        case let .removeVote(isUp, votedAt):
            String(localized: isUp
                ? .Products.actionHonourVoteStateReplaceUp(date: date(votedAt))
                : .Products.actionHonourVoteStateReplaceDown(date: date(votedAt)))
        case let .removeOtherVote(isUp, votedAt):
            String(localized: isUp
                ? .Products.actionHonourVoteStateRemoveOtherUp(date: date(votedAt))
                : .Products.actionHonourVoteStateRemoveOtherDown(date: date(votedAt)))
        case .alreadyVoted: String(localized: .Products.actionHonourVoteStateAlready)
        case let .changeTooSoon(availableAt):
            String(localized: .Products.actionHonourVoteStateChangeTooSoon(date: date(availableAt)))
        case let .noPointAvailable(availableAt):
            String(localized: .Products.actionHonourVoteStateNoPoint(date: date(availableAt)))
        case .notVoted: String(localized: .Products.actionHonourVoteStateNotVoted)
        case let .clearTooSoon(availableAt):
            String(localized: .Products.actionHonourVoteStateClearTooSoon(date: date(availableAt)))
        case .inProgress: String(localized: .Products.actionHonourVoteStateInProgress)
        case .notEligible: String(localized: .Products.actionHonourVoteStateNotEligible)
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
