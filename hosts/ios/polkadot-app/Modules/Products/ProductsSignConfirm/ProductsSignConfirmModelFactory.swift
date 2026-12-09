import Foundation
import FoundationExt
import TrUAPIHost
import ChainRegistry
import SubstrateSdk
import SubstrateSdkExt

protocol ProductsSignConfirmModelMaking {
    /// Build the confirmation view model from a signing review. No wallet
    /// resolution — the rust core signs after approval. Best-effort: a call
    /// that cannot be decoded is shown as raw hex (the user reviews it), so
    /// throwing is reserved for genuinely corrupt raw payloads.
    func makeModel(
        from input: ProductsSignConfirmInput,
        requester: PolkadotSigningRequester
    ) async throws -> ProductsSignConfirmModel
}

struct ProductsSignConfirmModelFactory: ProductsSignConfirmModelMaking {
    private let chainRegistry: ChainRegistryProtocol
    private let renderer: PolkadotSigningCallRenderer

    init(
        chainRegistry: ChainRegistryProtocol = ChainRegistryFacade.sharedRegistry,
        renderer: PolkadotSigningCallRenderer = PolkadotSigningCallRenderer()
    ) {
        self.chainRegistry = chainRegistry
        self.renderer = renderer
    }

    func makeModel(
        from input: ProductsSignConfirmInput,
        requester: PolkadotSigningRequester
    ) async throws -> ProductsSignConfirmModel {
        let content = try await makeContent(from: input)

        return ProductsSignConfirmModel(
            requester: requester,
            signingAccountText: signingAccountText(for: input),
            descriptionText: content.descriptionText,
            detailsText: content.detailsText,
            isTransaction: content.isTransaction
        )
    }
}

// MARK: - Content builders

private struct SigningContent {
    let descriptionText: String
    let detailsText: String
    let isTransaction: Bool
}

private extension ProductsSignConfirmModelFactory {
    func makeContent(from input: ProductsSignConfirmInput) async throws -> SigningContent {
        switch input {
        case let .signPayload(review):
            let (callBytes, genesisHash) = payloadCall(from: review)
            return try await makeTransactionContent(callBytes: callBytes, genesisHash: genesisHash)
        case let .createTransaction(review):
            let (callBytes, genesisHash) = transactionCall(from: review)
            return try await makeTransactionContent(callBytes: callBytes, genesisHash: genesisHash)
        case let .signRaw(review):
            let (payload, watermarked) = rawPayload(from: review)
            return try makeRawContent(payload: payload, watermarked: watermarked)
        case let .signVrf(review):
            return makeVrfContent(request: review.request)
        case let .content(review):
            return makeRenderedContent(review)
        }
    }

    /// The core rendered this review in full, so the sheet shows it as given and decodes nothing.
    func makeRenderedContent(_ review: ContentReview) -> SigningContent {
        SigningContent(
            descriptionText: review.title.callName,
            detailsText: review.blocks.map(\.text).joined(separator: "\n"),
            isTransaction: true
        )
    }

    func makeTransactionContent(callBytes: Data, genesisHash: Data) async throws -> SigningContent {
        let codingFactory = await codingFactory(forGenesis: genesisHash)
        let call = renderer.parseCall(from: callBytes, codingFactory: codingFactory)

        return try SigningContent(
            descriptionText: call.descriptionText,
            detailsText: renderer.callDetailsText(call, codingFactory: codingFactory),
            isTransaction: true
        )
    }

    func makeRawContent(payload: RawPayload, watermarked: Bool) throws -> SigningContent {
        let rawBytes: Data =
            switch payload {
            case let .bytes(data): data
            case let .payload(string): string.isHex() ? try Data(hexString: string) : Data(string.utf8)
            }
        let signingBytes = watermarked ? try renderer.wrappedBytes(rawBytes) : rawBytes

        return SigningContent(
            descriptionText: watermarked ? "Raw bytes" : "Unprotected signature: may authorize transactions",
            detailsText: signingBytes.toHex(includePrefix: true),
            isTransaction: !watermarked
        )
    }

    func makeVrfContent(request: HostAccountSignVrfRequest) -> SigningContent {
        let transcriptLabel = readableText(request.transcriptLabel)
        let lines = ["label: \(transcriptLabel)"] + request.items.map {
            "\(readableText($0.label)): \($0.value.toHex(includePrefix: true))"
        }

        return SigningContent(
            descriptionText: transcriptLabel,
            detailsText: lines.joined(separator: "\n"),
            isTransaction: false
        )
    }

    /// Transcript labels are domain-separation strings in practice but opaque bytes on the wire.
    func readableText(_ data: Data) -> String {
        data.printableUTF8String ?? data.toHex(includePrefix: true)
    }

    /// Best-effort coding factory for the chain; `nil` when the chain is not
    /// synced or the runtime is unavailable (the call then renders as raw hex).
    func codingFactory(forGenesis genesisHash: Data) async -> RuntimeCoderFactoryProtocol? {
        guard
            let chain = chainRegistry.getChainByGenesis(for: genesisHash.toHex()),
            let runtimeProvider = chainRegistry.getRuntimeProvider(for: chain.chainId),
            let codingFactory = try? await runtimeProvider.fetchCoderFactoryOperation().asyncExecute()
        else {
            return nil
        }

        return codingFactory
    }
}

// MARK: - Review extraction

private extension ProductsSignConfirmModelFactory {
    func signingAccountText(for input: ProductsSignConfirmInput) -> String {
        switch input {
        case let .signPayload(.product(_, request)): productAccountText(request.account)
        case let .signPayload(.legacyAccount(account, _)): productAccountText(account)
        case let .signRaw(.product(_, request, _)): productAccountText(request.account)
        case let .signRaw(.legacyAccount(account, _, _)): legacyAccountText(account)
        case let .createTransaction(.product(_, payload)): productAccountText(payload.signer)
        case let .createTransaction(.legacyAccount(account, _)): legacyAccountText(account)
        case let .signVrf(review): productAccountText(review.request.account)
        case let .content(review): originAccountText(review.origin)
        }
    }

    func originAccountText(_ origin: ConfirmationOrigin) -> String {
        switch origin {
        case let .productAccount(account): productAccountText(account)
        }
    }

    func legacyAccountText(_ account: LegacySigningAccount) -> String {
        switch account {
        case .identity: String(localized: .Products.signingPolkadotAccount)
        case let .product(account): productAccountText(account)
        }
    }

    func productAccountText(_ account: TrUAPIHostProductAccountId) -> String {
        let index =
            switch account.derivationIndex {
            case let .index(value): String(value)
            case let .raw(bytes): bytes.toHex(includePrefix: true)
            }
        return String(localized: .Products.signingProductAccount(
            productId: account.dotNsIdentifier.rawValue,
            index: index
        ))
    }

    func payloadCall(from review: SignPayloadReview) -> (call: Data, genesisHash: Data) {
        switch review {
        case let .product(_, request): (request.payload.method, request.payload.genesisHash)
        case let .legacyAccount(_, request): (request.payload.method, request.payload.genesisHash)
        }
    }

    func transactionCall(from review: CreateTransactionReview) -> (call: Data, genesisHash: Data) {
        switch review {
        case let .product(_, payload): (payload.callData, payload.genesisHash)
        case let .legacyAccount(_, payload): (payload.callData, payload.genesisHash)
        }
    }

    func rawPayload(from review: SignRawReview) -> (payload: RawPayload, watermarked: Bool) {
        switch review {
        case let .product(_, request, watermarked): (request.payload, watermarked)
        case let .legacyAccount(_, request, watermarked): (request.payload, watermarked)
        }
    }
}

private extension ConfirmationTitle {
    /// The call's pallet and function, as `Balances.transfer_keep_alive`.
    var callName: String {
        switch self {
        case let .call(moduleName, functionName): "\(moduleName).\(functionName)"
        }
    }
}

private extension ConfirmationBlock {
    var text: String {
        switch self {
        case let .json(json): json
        }
    }
}
