import Foundation
import Products
import TrUAPIHost

protocol TrUAPIConfirmationPresenting: Sendable {
    /// Present an action review, using the bridge's requester name when the review omits it.
    func confirm(review: UserConfirmationReview, from requesterName: String) async -> Bool
    func confirmPermission(
        review: UserConfirmationReview,
        from requesterName: String
    ) async -> TrUAPIPermissionDecision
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

    func confirm(review: UserConfirmationReview, from requesterName: String) async -> Bool {
        do {
            return try await dispatch(review: review, from: requesterName)
        } catch {
            logger.error("Failed to map confirmation review: \(error)")
            return false
        }
    }

    func confirmPermission(
        review: UserConfirmationReview,
        from _: String
    ) async -> TrUAPIPermissionDecision {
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
    func dispatch(review: UserConfirmationReview, from requesterName: String) async throws -> Bool {
        switch review {
        case .signPayload,
             .signRaw,
             .createTransaction:
            try await confirmSigning(for: review, from: requesterName)
        case let .statementStoreProductSign(statementReview):
            await confirmStatementSign(
                promptMapper.makeStatementSignRequest(from: statementReview)
            )
        case let .productSubtree(subtreeReview):
            await confirmAction(promptMapper.makeActionRequest(from: subtreeReview))
        case let .nftPurseDrain(drainReview):
            await confirmAction(promptMapper.makeActionRequest(from: drainReview))
        case .identityDisclosure,
             .accountAccess,
             .accountAlias:
            await confirmPermission(review: review, from: requesterName) != .deny
        case let .createProof(proofReview):
            try await confirmCreateProof(
                promptMapper.makeCreateProofRequest(from: proofReview)
            )
        case let .resourceAllocation(allocationReview):
            try await confirmAllowance(
                promptMapper.makeAllowanceRequest(from: allocationReview)
            )
        case let .signVrf(vrfReview):
            try await confirmSignVrf(
                promptMapper.makeSignVrfRequest(from: vrfReview)
            )
        }
    }

    /// Wraps the signing review as a confirm input and presents the sheet. The
    /// sheet renders the review directly (no wallet lookup); the rust core signs
    /// after approval.
    func confirmSigning(for review: UserConfirmationReview, from requesterName: String) async throws -> Bool {
        guard let input = ProductsSignConfirmInput(review: review) else {
            throw TrUAPIReviewMappingError.notASigningReview
        }

        return await presentSigning(input: input, requester: requesterName)
    }

    func presentSigning(input: ProductsSignConfirmInput, requester: String) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            await withCheckedContinuation { continuation in
                let context = ProductsSignConfirmContext(
                    requester: PolkadotSigningRequester(name: requester, iconUrl: nil),
                    input: input
                )
                context.setContinuation(continuation)
                pending.presenting(on: routerFacade.productsRouter).showSignConfirmation(with: context)
            }
        }
    }

    func confirmStatementSign(_ request: StatementSignConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: StatementSignDecision = await withCheckedContinuation { continuation in
                let context = StatementSignConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.presenting(on: routerFacade.productsRouter).showStatementSignPrompt(context: context)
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
                pending.presenting(on: routerFacade.productsRouter).showPrompt(context: context)
            }

            return decision.hostDecision
        }
    }

    func confirmAction(_ request: TrUAPIActionConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            await withCheckedContinuation { continuation in
                let context = TrUAPIActionConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.presenting(on: routerFacade.productsRouter).showActionConfirmation(context: context)
            }
        }
    }

    func confirmCreateProof(_ request: CreateProofConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: CreateProofDecision = await withCheckedContinuation { continuation in
                let context = CreateProofConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.presenting(on: routerFacade.productsRouter).showCreateProofPrompt(context: context)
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
                pending.presenting(on: routerFacade.productsRouter).showAllowancePrompt(context: context)
            }
            return decision == .approved
        }
    }

    func confirmSignVrf(_ request: SignVrfConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] pending in
            let decision: SignVrfDecision = await withCheckedContinuation { continuation in
                let context = SignVrfConfirmationContext(request: request)
                context.setContinuation(continuation)
                pending.presenting(on: routerFacade.productsRouter).showSignVrfPrompt(context: context)
            }
            return decision == .approved
        }
    }
}
