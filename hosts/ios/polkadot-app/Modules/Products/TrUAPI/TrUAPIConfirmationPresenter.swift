import Foundation
import Products
import TrUAPIHost

protocol TrUAPIConfirmationPresenting: Sendable {
    /// Throws when the user left a review unanswered whose refusal the core would store.
    func confirm(review: UserConfirmationReview) async throws -> Bool
    func confirmPermission(review: UserConfirmationReview) async -> TrUAPIPermissionDecision
}

/// Routes core-reviewed actions to the native confirmation surfaces exposed
/// through `ProductRoutersFacadeProtocol`, keyed off the typed
/// `UserConfirmationReview` so the full payload reaches each prompt.
/// Cancellation-aware: the rust core dropping its future (e.g. the product
/// closed mid-prompt) denies immediately; an already presented prompt
/// stays up and its late decision is discarded.
final class TrUAPIConfirmationPresenter: TrUAPIConfirmationPresenting, @unchecked Sendable {
    private let routerFacade: ProductRoutersFacadeProtocol
    private let promptMapper: TrUAPIReviewPromptMapping
    private let logger: LoggerProtocol

    init(
        routerFacade: ProductRoutersFacadeProtocol,
        promptMapper: TrUAPIReviewPromptMapping = TrUAPIReviewPromptMapper(),
        logger: LoggerProtocol = Logger.shared
    ) {
        self.routerFacade = routerFacade
        self.promptMapper = promptMapper
        self.logger = logger
    }

    func confirm(review: UserConfirmationReview) async throws -> Bool {
        if case let .calling(calling) = review {
            return try await confirmCalling(calling)
        }

        do {
            return try await dispatch(review: review)
        } catch let error as HostRejection {
            throw error
        } catch {
            logger.error("Failed to map confirmation review: \(error)")
            return false
        }
    }

    func confirmPermission(review: UserConfirmationReview) async -> TrUAPIPermissionDecision {
        switch review {
        case let .identityDisclosure(identityReview):
            await presentPermission(
                promptMapper.makePermissionRequest(from: identityReview)
            )
        case let .accountAccess(accessReview):
            await presentPermission(
                promptMapper.makePermissionRequest(from: accessReview)
            )
        case let .accountAlias(aliasReview):
            await presentPermission(
                promptMapper.makePermissionRequest(from: aliasReview)
            )
        default:
            .deny
        }
    }
}

private extension TrUAPIConfirmationPresenter {
    func dispatch(review: UserConfirmationReview) async throws -> Bool {
        switch review {
        case let .calling(calling):
            try await confirmCalling(calling)
        case .signPayload,
             .signRaw,
             .createTransaction,
             .signVrf,
             .content:
            try await confirmSigning(for: review)
        case let .statementStoreProductSign(statementReview):
            await confirmStatementSign(
                promptMapper.makeStatementSignRequest(from: statementReview)
            )
        case let .productSubtree(subtreeReview):
            await confirmAction(promptMapper.makeActionRequest(from: subtreeReview))
        case let .nftPurseDrain(drainReview):
            await confirmAction(promptMapper.makeActionRequest(from: drainReview))
        case let .honour(honourReview):
            await confirmAction(promptMapper.makeActionRequest(from: honourReview))
        case .chatAuthority, .mainPurseChatPayment, .profileDisclosure:
            throw HostRejection.Rejected(reason: "This host does not provide this Chat or profile review")
        case .identityDisclosure,
             .accountAccess,
             .accountAlias:
            await confirmPermission(review: review) != .deny
        case let .createProof(proofReview):
            try await confirmCreateProof(
                promptMapper.makeCreateProofRequest(from: proofReview)
            )
        case let .resourceAllocation(allocationReview):
            try await confirmAllowance(
                promptMapper.makeAllowanceRequest(from: allocationReview)
            )
        }
    }

    func confirmCalling(_ review: CallingReview) async throws -> Bool {
        let presentation = await NativeMediaPresentation(productId: review.productId.rawValue)
        return try await withTaskCancellationHandler {
            do {
                let result = try await presentation.confirmCalling(network: review.network, account: review.account)
                await presentation.close()
                return !Task.isCancelled && result
            } catch {
                await presentation.close()
                throw HostRejection.Rejected(reason: "the calling prompt was not answered")
            }
        } onCancel: {
            Task { @MainActor in presentation.cancelPrompt() }
        }
    }

    /// Wraps the signing review as a confirm input and presents the sheet. The
    /// sheet renders the review directly (no wallet lookup); the rust core signs
    /// after approval.
    func confirmSigning(for review: UserConfirmationReview) async throws -> Bool {
        guard let input = ProductsSignConfirmInput(review: review) else {
            throw TrUAPIReviewMappingError.notASigningReview
        }

        return await presentSigning(input: input, requester: signingRequester(for: review))
    }

    /// The product asking. A review the core rendered names it with the brand its manifest gives it; any
    /// other review is named by the asking product's id.
    func signingRequester(for review: UserConfirmationReview) -> PolkadotSigningRequester {
        if case let .content(content) = review {
            let brand = content.requester.brand
            return PolkadotSigningRequester(
                name: brand?.displayName ?? content.requester.productId.rawValue,
                icon: brand?.icon
            )
        }
        let name = confirmationAskingProduct(review: review)?.rawValue
            ?? String(localized: .Products.signingUnknownCaller)
        return PolkadotSigningRequester(name: name, icon: nil)
    }

    func presentSigning(input: ProductsSignConfirmInput, requester: PolkadotSigningRequester) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            await withCheckedContinuation { continuation in
                let context = ProductsSignConfirmContext(
                    requester: requester,
                    input: input
                )
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showSignConfirmation(with: context))
            }
        }
    }

    func confirmStatementSign(_ request: StatementSignConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: StatementSignDecision = await withCheckedContinuation { continuation in
                let context = StatementSignConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showStatementSignPrompt(context: context))
            }
            return decision == .approved
        }
    }

    func presentPermission(_ request: TrUAPIPermissionRequest) async -> TrUAPIPermissionDecision {
        await awaitDecision(cancelled: .deny) { [routerFacade] pending in
            let decision: Products.PermissionDecision = await withCheckedContinuation { continuation in
                let context = ProductPermissionContext(
                    productId: request.productId,
                    permissions: request.permissions
                )
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showPrompt(context: context))
            }

            return decision.hostDecision
        }
    }

    func confirmAction(_ request: TrUAPIActionConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            await withCheckedContinuation { continuation in
                let context = TrUAPIActionConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showActionConfirmation(context: context))
            }
        }
    }

    func confirmCreateProof(_ request: CreateProofConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: CreateProofDecision = await withCheckedContinuation { continuation in
                let context = CreateProofConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showCreateProofPrompt(context: context))
            }
            return decision == .approved
        }
    }

    func confirmAllowance(_ request: TrUAPIAllowanceRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: AllowancePromptDecision = await withCheckedContinuation { continuation in
                let context = AllowancePromptContext(
                    productId: request.productId,
                    resources: request.resources
                )
                context.setContinuation(continuation)
                pending.track(routerFacade.productsRouter.showAllowancePrompt(context: context))
            }
            return decision == .approved
        }
    }
}
