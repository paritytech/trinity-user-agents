import Foundation
import IssueMonitoring
import Testing
import TrUAPIHost

@testable import polkadot_app

/// A node the app sends Plain is a warning, so it is captured and grouped on its name. Dashboards filter on the
/// reason and the face, which come from closed sets; the material id is detail read once the event is found.
@Suite("Materials node Plain event")
struct MaterialsNodePlainEventTests {
    private static let origin = HostEventOrigin(
        launchID: UUID(uuidString: "D93FE846-8F3C-4CFA-A440-402B6F7B43D3")!,
        osVersion: "26.5",
        appVersion: "1.2.3",
        appBuild: 456,
        appVariant: "test"
    )

    @Test func aFailedMaterialIsCapturedWithItsReasonFaceAndMaterialId() {
        let event = MaterialsNodePlainEvent(
            reason: .unsupported,
            context: .pocketCard(cardId: "humanity"),
            material: Data(repeating: 0xAB, count: 32)
        )

        #expect(
            event.hostEvent(origin: Self.origin, monotonicMilliseconds: 7)
                == HostEvent(
                    name: "host.materials.node_plain",
                    level: .warning,
                    fingerprint: ["host.materials.node_plain"],
                    tags: [
                        "host.app_variant": "test",
                        "host.platform": "ios",
                        "host.native_app_version": "1.2.3",
                        "materials.reason": "unsupported",
                        "materials.context": "pocket_card"
                    ],
                    extras: [
                        "host.app_build": .integer(456),
                        "event.monotonic_ms": .integer(7),
                        "materials.material_id": .string(String(repeating: "ab", count: 32))
                    ]
                )
        )
    }

    @Test func aNodeOverBudgetNamesNoMaterial() {
        let event = MaterialsNodePlainEvent(
            reason: .limitExceeded,
            context: .pocketCard(cardId: "humanity"),
            material: nil
        )

        #expect(
            event.hostEvent(origin: Self.origin, monotonicMilliseconds: 7)
                == HostEvent(
                    name: "host.materials.node_plain",
                    level: .warning,
                    tags: [
                        "host.app_variant": "test",
                        "host.platform": "ios",
                        "host.native_app_version": "1.2.3",
                        "materials.reason": "limit_exceeded",
                        "materials.context": "pocket_card"
                    ],
                    extras: [
                        "host.app_build": .integer(456),
                        "event.monotonic_ms": .integer(7)
                    ]
                )
        )
    }
}
