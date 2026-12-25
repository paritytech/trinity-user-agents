import Foundation
import Testing
import TrUAPIHost

struct HostBridgeDefaultsTests {
    @Test
    func localizedTimestampsRespectDSTAndLocalMidnight() async throws {
        let bridge = StubHostBridge()
        let parser = ISO8601DateFormatter()
        let instants = [
            "2024-03-10T06:59:00Z", "2024-03-10T07:01:00Z",
            "2024-03-10T04:59:00Z", "2024-03-10T05:01:00Z",
            "2024-11-03T05:30:00Z", "2024-11-03T06:30:00Z",
        ].map { UInt64(parser.date(from: $0)!.timeIntervalSince1970 * 1_000) }
        let response = try await bridge.localizeTimestamps(request: .init(
            timestampsMs: instants, languageTag: "en-US", timeZone: "America/New_York"
        ))
        #expect(response.timestamps[2].localDate == "2024-03-09")
        #expect(response.timestamps[3].localDate == "2024-03-10")
        let expected = DateFormatter()
        expected.locale = Locale(identifier: "en-US")
        expected.timeZone = TimeZone(identifier: "America/New_York")
        expected.timeStyle = .short
        #expect(response.timestamps[0].time == expected.string(from: parser.date(from: "2024-03-10T06:59:00Z")!))
        #expect(response.timestamps[1].time == expected.string(from: parser.date(from: "2024-03-10T07:01:00Z")!))
        #expect(response.timestamps[4].time == response.timestamps[5].time)
        #expect(response.timestamps[4].dateTime != response.timestamps[5].dateTime)

        let changed = try await bridge.localizeTimestamps(request: .init(
            timestampsMs: instants, languageTag: "fr-FR", timeZone: "Europe/Paris"
        ))
        #expect(changed.timestamps[2].localDate == "2024-03-10")
        #expect(changed.timestamps[0].date != response.timestamps[0].date)
    }

    @Test
    func localizedDateKeysStayGregorianAndUnknownZonesAreRejected() async throws {
        let bridge = StubHostBridge()
        let response = try await bridge.localizeTimestamps(request: .init(
            timestampsMs: [0], languageTag: "th-TH-u-ca-buddhist", timeZone: "Asia/Bangkok"
        ))
        #expect(response.timestamps[0].localDate == "1970-01-01")
        await #expect(throws: HostRejection.self) {
            try await bridge.localizeTimestamps(request: .init(
                timestampsMs: [0], languageTag: "en-US", timeZone: "Not/AZone"
            ))
        }
    }

    @Test
    func processPermissionAdministrationListsImportsAndClosesOnlyRevokedExecutions() async throws {
        let bridge = StubHostBridge()
        let runtime = try TrUAPIHostRuntime(
            bridge: bridge,
            runtimeConfig: HostRuntimeConfig(
                hostName: "permission-tests", stack: previewnetStack(),
                databaseDirectory: temporaryDatabaseDirectory(), installationStatus: .active
            ),
            remoteConfig: CoreRemoteConfigStore.open(storage: nil),
            workerEngine: NoWorkers()
        )
        let productId = try ProductId("demo.testnet")
        let product = try runtime.openAppExecution(bridge: bridge, productId: productId)
        let other = try runtime.openAppExecution(bridge: bridge, productId: ProductId("other.testnet"))
        defer {
            product.close()
            other.close()
            runtime.disconnect()
        }
        let request = PermissionAuthorizationRequest.device(.camera)
        try await runtime.setPermissionAuthorizationStatus(productId: productId, request: request, status: .authorized)
        #expect(!product.isClosed())
        #expect(try await runtime.permissionAuthorizationProducts().contains("demo.testnet"))
        #expect(try await runtime.permissionAuthorizations(productId: productId).contains {
            $0.request == request && $0.status == .authorized
        })
        let revision = try runtime.permissionAuthorizationRevision(productId: productId)
        try await runtime.setPermissionAuthorizationStatus(productId: productId, request: request, status: .notDetermined)
        #expect(product.isClosed())
        #expect(!other.isClosed())
        #expect(try await runtime.setPermissionAuthorizationStatusIfCurrent(
            productId: productId, request: request, status: .authorized, revision: revision
        ) == false)
        _ = try await runtime.importPermissionAuthorizations(
            productId: productId, entries: [.init(request: request, status: .authorized)]
        )
        #expect(try await runtime.permissionAuthorizations(productId: productId).contains {
            $0.request == request && $0.status == .notDetermined
        })
        #expect(bridge.coreLogs.contains("permissions changed demo.testnet"))
    }

    /// An app that never implemented cards must say so, not pretend it covered or turned one.
    @Test
    func defaultExpandedCardIsUnsupported() async throws {
        let bridge: HostBridge = StubHostBridge()

        let cover = try await bridge.setExpandedCardCovered(covered: true)
        let turn = try await bridge.turnExpandedCard(side: .back)

        #expect(cover == .unsupported && turn == .unsupported)
    }

    /// A host that picks contacts but never lists usernames must say so, not
    /// hand the game product an empty list.
    @Test
    func defaultContactUsernamesIsUnsupported() throws {
        let bridge: ContactsHostBridge = PickContactsBridge()

        let listing = try bridge.contactUsernames(productId: ProductId("dim2.dot"))

        #expect(listing == .unsupported)
    }
}

private final class PickContactsBridge: ContactsHostBridge, @unchecked Sendable {
    func contacts(lookup: HostContactLookup) throws -> HostContactMatches {
        HostContactMatches(accounts: lookup.handles.map { _ in nil })
    }

    func pickContact(productId _: ProductId) async throws -> HostContactPick {
        .dismissed
    }
}
