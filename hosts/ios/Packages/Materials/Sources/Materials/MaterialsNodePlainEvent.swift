import Foundation
import IssueMonitoring
import SubstrateSdk
import TrUAPIHost

/// A Materials node the app sent Plain for its own reason: a shader that did not compile, an image argument it could
/// not use, or a GPU budget it could not keep. It names the reason, the face and the material, never the card's
/// content. The core logs its own Plain answers, so they are not this event.
struct MaterialsNodePlainEvent: Equatable {
    static let name = "host.materials.node_plain"

    let reason: MaterialFailure
    let context: RenderContext
    let material: Bytes32?

    /// A warning, so the event is captured: a card in the field lost its Materials.
    func hostEvent(origin: HostEventOrigin, monotonicMilliseconds: Int) -> HostEvent {
        var extras: [String: HostEventValue] = [:]
        extras["materials.material_id"] = material.map { .string($0.toHex()) }

        return .make(
            name: Self.name,
            origin: origin,
            monotonicMilliseconds: monotonicMilliseconds,
            level: .warning,
            tags: [
                "materials.reason": reason.tagValue,
                "materials.context": context.tagValue
            ],
            extras: extras
        )
    }
}

private extension MaterialFailure {
    var tagValue: String {
        switch self {
        case .notFound: "not_found"
        case .integrity: "integrity"
        case .invalidMaterial: "invalid_material"
        case .invalidStack: "invalid_stack"
        case .limitExceeded: "limit_exceeded"
        case .unsupported: "unsupported"
        }
    }
}

private extension RenderContext {
    var tagValue: String {
        switch self {
        case .chatMessage: "chat_message"
        case .inputWidget: "input_widget"
        case .pocketCard: "pocket_card"
        case .pocketCardBack: "pocket_card_back"
        case .chatRoomFooter: "chat_room_footer"
        }
    }
}
