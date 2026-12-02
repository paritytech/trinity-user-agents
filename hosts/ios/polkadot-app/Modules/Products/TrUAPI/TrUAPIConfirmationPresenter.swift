import Foundation
import Products
import TrUAPIHost

protocol TrUAPIConfirmationPresenting: Sendable {
    /// Present an action review, naming the bridge's requester when the review omits it.
    func confirm(review: UserConfirmationReview, from requester: PolkadotSigningRequester) async -> Bool
    func confirmPermission(
        review: UserConfirmationReview,
        from requester: PolkadotSigningRequester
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

    func confirm(review: UserConfirmationReview, from requester: PolkadotSigningRequester) async -> Bool {
        do {
            return try await dispatch(review: review, from: requester)
        } catch {
            logger.error("Failed to map confirmation review: \(error)")
            return false
        }
    }

    func confirmPermission(
        review: UserConfirmationReview,
        from _: PolkadotSigningRequester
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
    func dispatch(review: UserConfirmationReview, from requester: PolkadotSigningRequester) async throws -> Bool {
        switch review {
        case .signPayload,
             .signRaw,
             .createTransaction:
            try await confirmSigning(for: review, from: requester)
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
            await confirmPermission(review: review, from: requester) != .deny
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
    func confirmSigning(for review: UserConfirmationReview, from requester: PolkadotSigningRequester) async throws -> Bool {
        guard let input = ProductsSignConfirmInput(review: review) else {
            throw TrUAPIReviewMappingError.notASigningReview
        }

        return await presentSigning(input: input, requester: requester)
    }

    func presentSigning(input: ProductsSignConfirmInput, requester: PolkadotSigningRequester) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            await withCheckedContinuation { continuation in
                let context = ProductsSignConfirmContext(
                    requester: requester,
                    input: input
                )
                context.setContinuation(continuation)
                routerFacade.productsRouter.showSignConfirmation(with: context)
            }
        }
    }

    func confirmStatementSign(_ request: StatementSignConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            let decision: StatementSignDecision = await withCheckedContinuation { continuation in
                let context = StatementSignConfirmationContext(request: request)
                context.setContinuation(continuation)
                routerFacade.productsRouter.showStatementSignPrompt(context: context)
            }
            return decision == .approved
        }
    }

    func presentPermission(_ request: TrUAPIPermissionRequest) async -> TrUAPIPermissionDecision {
        await awaitDecision(cancelled: .deny) { [routerFacade] _ in
            let decision: Products.PermissionDecision = await withCheckedContinuation { continuation in
                let context = ProductPermissionContext(
                    productId: request.productId,
                    permissions: request.permissions
                )
                context.setContinuation(continuation)
                routerFacade.productsRouter.showPrompt(context: context)
            }

            return decision.hostDecision
        }
    }

    func confirmAction(_ request: TrUAPIActionConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            await withCheckedContinuation { continuation in
                let context = TrUAPIActionConfirmationContext(request: request)
                context.setContinuation(continuation)
                routerFacade.productsRouter.showActionConfirmation(context: context)
            }
        }
    }

    func confirmCreateProof(_ request: CreateProofConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            let decision: CreateProofDecision = await withCheckedContinuation { continuation in
                let context = CreateProofConfirmationContext(request: request)
                context.setContinuation(continuation)
                routerFacade.productsRouter.showCreateProofPrompt(context: context)
            }
            return decision == .approved
        }
    }

    func confirmAllowance(_ request: TrUAPIAllowanceRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            let decision: AllowancePromptDecision = await withCheckedContinuation { continuation in
                let context = AllowancePromptContext(
                    productId: request.productId,
                    resources: request.resources
                )
                context.setContinuation(continuation)
                routerFacade.productsRouter.showAllowancePrompt(context: context)
            }
            return decision == .approved
        }
    }

    func confirmSignVrf(_ request: SignVrfConfirmationRequest) async -> Bool {
        await awaitDecision(cancelled: false) { [routerFacade] _ in
            let decision: SignVrfDecision = await withCheckedContinuation { continuation in
                let context = SignVrfConfirmationContext(request: request)
                context.setContinuation(continuation)
                routerFacade.productsRouter.showSignVrfPrompt(context: context)
            }
            return decision == .approved
        }
    }
}

extension PolkadotSigningRequester {
    /// The product or paired host a confirmation names. A paired host that gave no name shows as "host".
    init(requester: ConfirmationRequester) {
        switch requester {
        case let .product(productId):
            self.init(name: productId.rawValue, iconUrl: nil)
        case let .pairedHost(host, _):
            self.init(name: host.hostName ?? "host", iconUrl: host.hostIcon.flatMap(URL.init(string:)))
        }
    }
}
