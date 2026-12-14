import CoreGraphics
import Testing
@testable import PolkadotUI

/// A `Touch` node and the chat around it share each finger. The decision says which of them keeps it, so a wrong
/// answer either scrolls the chat under a slider or freezes the chat over a card.
struct WidgetDragDecisionTests {
    @Test(
        "Each finger movement goes to the node or to the chat",
        arguments: [
            (WidgetTouchNode.Drag.any, CGVector(dx: 0, dy: 0), WidgetDragDecision.begin),
            (.any, CGVector(dx: 0, dy: 30), .begin),
            (.horizontal, CGVector(dx: 9, dy: 0), .undecided),
            (.horizontal, CGVector(dx: 10, dy: 0), .begin),
            (.horizontal, CGVector(dx: 8, dy: 6), .begin),
            (.horizontal, CGVector(dx: 0, dy: 10), .fail),
            (.horizontal, CGVector(dx: 6, dy: 8), .fail),
            (.horizontal, CGVector(dx: 7.1, dy: 7.1), .fail)
        ]
    )
    func decidesWhoKeepsTheFinger(drag: WidgetTouchNode.Drag, moved: CGVector, expected: WidgetDragDecision) {
        #expect(drag.decision(movedBy: moved) == expected)
    }
}
