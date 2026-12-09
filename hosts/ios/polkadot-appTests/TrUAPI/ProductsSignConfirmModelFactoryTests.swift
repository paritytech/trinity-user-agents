import Foundation
import Testing
import SubstrateSdk
import TrUAPIHost
@testable import polkadot_app

struct ProductsSignConfirmModelFactoryTests {
    private let requester = PolkadotSigningRequester(name: "test.product.dot", icon: nil)

    private func makeFactory() -> ProductsSignConfirmModelFactory {
        ProductsSignConfirmModelFactory(chainRegistry: MockChainRegistry())
    }

    // MARK: - Transaction cases fall back to raw when the chain is unavailable

    @Test func signPayloadProductFallsBackToRawCall() async throws {
        let method = try Data.randomOrError(of: 12)
        let account = TrUAPIHostProductAccountId(dotNsIdentifier: try! ProductId("p.dot"), derivationIndex: .index(0))
        let input = ProductsSignConfirmInput.signPayload(
            .product(
                callingProductId: try! ProductId("test.product.dot"),
                request: HostSignPayloadRequest(account: account, payload: Self.makeHostSignPayloadData(method: method))
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.isTransaction)
        #expect(model.descriptionText == "Raw call")
        #expect(!model.detailsText.isEmpty)
        #expect(model.requester.name == "test.product.dot")
    }

    @Test func signPayloadLegacyFallsBackToRawCall() async throws {
        let method = try Data.randomOrError(of: 12)
        let input = ProductsSignConfirmInput.signPayload(
            .legacyAccount(
                account: TrUAPIHostProductAccountId(
                    dotNsIdentifier: try! ProductId("p.dot"),
                    derivationIndex: .index(0)
                ),
                request: HostSignPayloadWithLegacyAccountRequest(
                    signer: "5Fff",
                    payload: Self.makeHostSignPayloadData(method: method)
                )
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.isTransaction)
        #expect(model.descriptionText == "Raw call")
    }

    @Test func createTransactionProductFallsBackToRawCall() async throws {
        let signer = TrUAPIHostProductAccountId(dotNsIdentifier: try! ProductId("p.dot"), derivationIndex: .index(1))
        let input = try ProductsSignConfirmInput.createTransaction(.product(
            callingProductId: try! ProductId("test.product.dot"),
            payload: ProductAccountTxPayload(
                signer: signer,
                genesisHash: Data.randomOrError(of: 32),
                callData: Data.randomOrError(of: 20),
                extensions: [],
                txExtVersion: 0
            )
        ))

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.isTransaction)
        #expect(model.descriptionText == "Raw call")
    }

    @Test func createTransactionLegacyFallsBackToRawCall() async throws {
        let input = try ProductsSignConfirmInput.createTransaction(.legacyAccount(
            account: .identity,
            payload: LegacyAccountTxPayload(
                signer: Data.randomOrError(of: 32),
                genesisHash: Data.randomOrError(of: 32),
                callData: Data.randomOrError(of: 10),
                extensions: [],
                txExtVersion: 5
            )
        ))

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.isTransaction)
        #expect(model.descriptionText == "Raw call")
    }

    // MARK: - Raw signing wraps the payload and is not a transaction

    @Test func signRawBytesWrapsForDisplay() async throws {
        let bytes = try Data.randomOrError(of: 16)
        let account = TrUAPIHostProductAccountId(dotNsIdentifier: try! ProductId("p.dot"), derivationIndex: .index(0))
        let input = ProductsSignConfirmInput.signRaw(
            .product(
                callingProductId: try! ProductId("test.product.dot"),
                request: HostSignRawRequest(account: account, payload: .bytes(bytes: bytes)),
                watermarked: true
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(!model.isTransaction)
        #expect(model.descriptionText == "Raw bytes")
        #expect(model.detailsText == Self.wrapped(bytes).toHex(includePrefix: true))
    }

    @Test func signRawStringPayloadWrapsForDisplay() async throws {
        let input = ProductsSignConfirmInput.signRaw(
            .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(signer: "5Fff", payload: .payload(payload: "hello")),
                watermarked: true
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(!model.isTransaction)
        #expect(model.detailsText == Self.wrapped(Data("hello".utf8)).toHex(includePrefix: true))
    }

    @Test(arguments: [false, true]) func signRawInvalidHexPayloadThrows(watermarked: Bool) async {
        let input = ProductsSignConfirmInput.signRaw(
            .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(signer: "5Fff", payload: .payload(payload: "0xZZ")),
                watermarked: watermarked
            )
        )

        await #expect(throws: (any Error).self) {
            _ = try await makeFactory().makeModel(from: input, requester: requester)
        }
    }

    @Test(arguments: [false, true]) func unwatermarkedSigningWarnsAndDisplaysExactBytes(legacy: Bool) async throws {
        let bytes = Data(repeating: 0x11, count: 32)
        let review: SignRawReview = legacy
            ? .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(
                    signer: "5Fff",
                    payload: .payload(payload: bytes.toHex(includePrefix: true))
                ),
                watermarked: false
            )
            : .product(
                callingProductId: try! ProductId("test.product.dot"),
                request: HostSignRawRequest(
                    account: TrUAPIHostProductAccountId(
                        dotNsIdentifier: try! ProductId("p.dot"),
                        derivationIndex: .index(0)
                    ),
                    payload: .bytes(bytes: bytes)
                ),
                watermarked: false
            )

        let model = try await makeFactory().makeModel(from: .signRaw(review), requester: requester)

        #expect(model.isTransaction)
        #expect(model.descriptionText == "Unprotected signature: may authorize transactions")
        #expect(model.detailsText == bytes.toHex(includePrefix: true))
    }

    // MARK: - The sheet names the account that signs

    /// The person approves a signature with one account, so the sheet says which.
    @Test func productSignatureNamesTheProductAccount() async throws {
        let input = ProductsSignConfirmInput.signRaw(
            .product(
                callingProductId: nil,
                request: HostSignRawRequest(
                    account: TrUAPIHostProductAccountId(
                        dotNsIdentifier: try! ProductId("p.dot"),
                        derivationIndex: .index(3)
                    ),
                    payload: .bytes(bytes: Data([0x01]))
                ),
                watermarked: true
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.signingAccountText == "Product account p.dot #3")
    }

    /// The identity account belongs to no product, so the sheet must not name one.
    @Test func identitySignatureNamesThePolkadotAccount() async throws {
        let input = ProductsSignConfirmInput.signRaw(
            .legacyAccount(
                account: .identity,
                request: HostSignRawWithLegacyAccountRequest(signer: "5Fff", payload: .payload(payload: "hello")),
                watermarked: true
            )
        )

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.signingAccountText == "Polkadot account")
    }

    @Test func signVrfShowsTheTranscriptLabelOnTheSigningSheet() async throws {
        let input = ProductsSignConfirmInput.signVrf(SignVrfReview(
            callingProductId: try! ProductId("caller.dot"),
            request: HostAccountSignVrfRequest(
                account: TrUAPIHostProductAccountId(
                    dotNsIdentifier: try! ProductId("p.dot"),
                    derivationIndex: .index(0)
                ),
                transcriptLabel: Data("lottery".utf8),
                items: [VrfTranscriptItem(label: Data("round".utf8), value: Data([0x01, 0x02]))]
            )
        ))

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(
            (model.signingAccountText, model.descriptionText, model.detailsText)
                == ("Product account p.dot #0", "lottery", "label: lottery\nround: 0x0102")
        )
        #expect(!model.isTransaction)
    }

    /// The core rendered the review in full, so the sheet shows it as given, with nothing decoded.
    @Test func contentShowsTheCallTheCoreRenderedOnTheSigningSheet() async throws {
        let input = ProductsSignConfirmInput.content(ContentReview(
            requester: ConfirmationRequester(productId: try! ProductId("caller.dot"), brand: nil),
            origin: .productAccount(TrUAPIHostProductAccountId(
                dotNsIdentifier: try! ProductId("p.dot"),
                derivationIndex: .index(0)
            )),
            title: .call(moduleName: "System", functionName: "remark"),
            blocks: [.json("{}")]
        ))

        let model = try await makeFactory().makeModel(from: input, requester: requester)

        #expect(model.signingAccountText == "Product account p.dot #0")
        #expect(model.descriptionText == "System.remark")
        #expect(model.detailsText == "{}")
        #expect(model.isTransaction)
    }
}

private extension ProductsSignConfirmModelFactoryTests {
    static func makeHostSignPayloadData(method: Data) -> HostSignPayloadData {
        HostSignPayloadData(
            blockHash: Data(repeating: 0x01, count: 32),
            blockNumber: Data([0x01, 0x00, 0x00, 0x00]),
            era: Data([0x00]),
            genesisHash: Data(repeating: 0x02, count: 32),
            method: method,
            nonce: Data([0x05, 0x00, 0x00, 0x00]),
            specVersion: Data([0x0A, 0x00, 0x00, 0x00]),
            tip: Data([0x00]),
            transactionVersion: Data([0x02, 0x00, 0x00, 0x00]),
            signedExtensions: ["CheckNonce"],
            version: 4,
            assetId: nil,
            metadataHash: nil,
            mode: nil,
            withSignedTransaction: nil
        )
    }

    static func wrapped(_ message: Data) -> Data {
        Data("<Bytes>".utf8) + message + Data("</Bytes>".utf8)
    }
}
