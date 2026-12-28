import BigInt
import Foundation
import MessageExchangeKit
import SubstrateSdk
import Testing
import TrUAPIHost

@testable import polkadot_app

struct PolkadotHandshakeServiceTests {
    @Test func codeFromAnotherStackIsRefusedWithTheLinkThatFixesIt() async throws {
        let service = try makeService(stack: TestStacks.polkadot())

        let refusal = try await #require(throws: PairingError.self) {
            try await service.prepareInput(for: makePairingUrl(stackIds: ["0x01"]))
        }

        guard case let .StackRefused(.otherStack(name, link)) = refusal else {
            Issue.record("Expected otherStack, got \(refusal)")
            return
        }
        #expect(name == "Polkadot")

        // Once the other device opens the link, its new code names that link's key.
        let queryItems = URLComponents(string: link)?.queryItems
        let ownStackId = try #require(queryItems?.first { $0.name == "key" }?.value)
        #expect(try await service.prepareInput(for: makePairingUrl(stackIds: [ownStackId])) != nil)
    }

    @Test func codeThatNamesNoStackIsAccepted() async throws {
        let service = try makeService(stack: TestStacks.polkadot())

        #expect(try await service.prepareInput(for: makePairingUrl(stackIds: [])) != nil)
    }

    /// Hosts older than the stack check may send a code the core cannot read, and the app still pairs with them.
    @Test func codeOnlyTheAppReadsIsAccepted() async throws {
        let service = try makeService(stack: TestStacks.polkadot())
        let url = try makePairingUrl(stackIds: [], hexPrefix: true)

        #expect(try await service.prepareInput(for: url) != nil)
    }
}

private extension PolkadotHandshakeServiceTests {
    func makeService(stack: Stack) throws -> PolkadotHandshakeService {
        try PolkadotHandshakeService(
            rootWallet: MockWalletManager.mockedWallet(),
            identityWallet: MockWalletManager.mockedWallet(),
            chatEncryptorFactory: X25519ChaChaPolyEncryptorFactory(privateKey: .init()),
            ssoEncryptorFactory: X25519ChaChaPolyEncryptorFactory(privateKey: .init()),
            sssManager: MockAllowanceManager(),
            chainRegistry: MockChainRegistry(),
            stack: stack
        )
    }

    func makePairingUrl(stackIds: [String], hexPrefix: Bool = false) throws -> URL {
        let encoder = ScaleEncoder()
        try UInt8(1).encode(scaleEncoder: encoder)
        try encoder.appendRaw(data: Data.randomOrError(of: 32))
        try encoder.appendRaw(data: Data.randomOrError(of: 32))
        try BigUInt(1 + stackIds.count).encode(scaleEncoder: encoder)
        try UInt8(1).encode(scaleEncoder: encoder)
        try "Test Host".encode(scaleEncoder: encoder)
        for stackId in stackIds {
            try UInt8(0).encode(scaleEncoder: encoder)
            try "stack".encode(scaleEncoder: encoder)
            try stackId.encode(scaleEncoder: encoder)
        }

        let handshake = encoder.encode().toHex(includePrefix: hexPrefix)
        return try #require(URL(string: "\(DeeplinkTestSchemes.active)://pair?handshake=\(handshake)"))
    }
}
