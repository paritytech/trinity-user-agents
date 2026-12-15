import CoreGraphics
import Foundation
import GPURendering
import Testing
import TrUAPIHost
@testable import Materials

/// A Touch node keeps its trail, fired triggers and replay clock while it stays the same node at the same size, and
/// each Materials node reads the Touch node the core puts around it.
@Suite("Materials touch areas", .timeLimit(.minutes(2)))
@MainActor
struct MaterialsTouchAreaTests {
    @Test func aTouchNodeKeepsItsAreaWhileItsPropsAndSizeStay() throws {
        // Given
        let face = try makeFace()
        let size = CGSize(width: 100, height: 50)
        face.show(touch(scratch, [materials()]))
        let kept = try #require(face.touchArea(at: 0, size: size))

        // When
        face.show(.box(modifiers: [], props: BoxProps(contentAlignment: nil), children: [touch(scratch, [])]))

        // Then
        #expect(face.touchArea(at: 0, size: size) === kept)
    }

    @Test func aTouchNodeWithNewPropsOrANewSizeStartsAgain() throws {
        // Given
        let face = try makeFace()
        let size = CGSize(width: 100, height: 50)
        face.show(touch(scratch, []))
        let first = try #require(face.touchArea(at: 0, size: size))

        // When
        let resized = face.touchArea(at: 0, size: CGSize(width: 120, height: 50))
        face.show(touch(drag, []))
        let restyled = face.touchArea(at: 0, size: CGSize(width: 120, height: 50))

        // Then
        #expect(resized !== first)
        #expect(restyled !== resized)
    }

    /// A Materials node must not draw the trail of the Touch node's old props until the new one is laid out.
    @Test func aTouchNodeWithNewPropsDropsItsAreaUntilItIsLaidOutAgain() throws {
        // Given
        let face = try makeFace()
        face.show(touch(scratch, [materials()]))
        let first = try #require(face.touchArea(at: 0, size: CGSize(width: 100, height: 50)))
        let readBefore = face.touchArea(forNode: 0)

        // When
        face.show(touch(drag, [materials()]))

        // Then
        #expect(readBefore === first)
        #expect(face.touchArea(forNode: 0) == nil)
    }

    @Test func aMaterialsNodeFindsTheTouchNodeAroundIt() {
        // Given
        let tree = RendererNode.box(
            modifiers: [],
            props: BoxProps(contentAlignment: nil),
            children: [materials(), touch(scratch, [materials(), touch(scratch, [materials()])])]
        )

        // When
        let layout = MaterialsTouchLayout(tree: tree, takesTouch: rendererTouchNodes(tree: tree))

        // Then
        #expect(layout.enclosingTouch == [1: 0, 2: 0])
        #expect(layout.touchProps == [scratch, nil])
    }

    /// A Gesture is layout to the finger: the Materials node inside it still reads the Touch node around it.
    @Test func aMaterialsNodeUnderAGestureFindsTheTouchNodeAroundIt() {
        // Given
        let gesture = RendererNode.gesture(
            modifiers: [],
            props: GestureProps(
                tapAction: nil,
                pan: nil,
                accessibilityLabel: nil,
                enabled: nil,
                hapticOnComplete: nil,
                key: nil,
                feel: nil
            ),
            children: [materials()]
        )
        let tree = touch(scratch, [gesture])

        // When
        let layout = MaterialsTouchLayout(tree: tree, takesTouch: rendererTouchNodes(tree: tree))

        // Then
        #expect(layout.enclosingTouch == [0: 0])
        #expect(layout.touchProps == [scratch])
    }

    /// A nested Touch node takes no touch and lays out its children like a Box, so the Materials node inside draws
    /// the finger and trail of the Touch node around both, as the core resolves it.
    @Test func aMaterialsNodeUnderANestedTouchNodeReadsTheOuterArea() throws {
        // Given
        let face = try makeFace()
        let trail = TouchProps(drag: .any, trail: TrailProps(radius: 20), triggers: [], replay: nil)
        let column = RendererNode.column(
            modifiers: [],
            props: ColumnProps(horizontalAlignment: nil, verticalArrangement: nil),
            children: [touch(scratch, [materials()])]
        )
        face.show(touch(trail, [column]))

        // When
        let outer = try #require(face.touchArea(at: 0, size: CGSize(width: 100, height: 50)))

        // Then
        #expect(face.touchArea(at: 1, size: CGSize(width: 100, height: 50)) == nil)
        #expect(face.touchArea(forNode: 0) === outer)
    }

    @Test func aSampleMovesTheRevision() {
        // Given
        let native = StubNativeTouchArea()
        native.actions = ["fired"]
        let area = MaterialsTouchArea(native: native, props: scratch, size: CGSize(width: 10, height: 10))

        // When
        let actions = area.sample(.down, at: CGPoint(x: 2, y: 3), time: 5)

        // Then
        #expect(area.revision == 1)
        #expect(actions == ["fired"])
        #expect(native.samples == [StubNativeTouchArea.Sample(phase: .down, point: CGPoint(x: 2, y: 3), seconds: 5)])
    }

    /// With the remote switch off the core resolves no Materials, so a Touch node must not keep the finger from the
    /// chat either.
    @Test func aFaceThatTakesNoTouchHandsOutNoArea() throws {
        // Given
        let face = try makeFace(takesTouch: false)

        // When
        face.show(touch(scratch, [materials()]))

        // Then
        #expect(face.touchArea(at: 0, size: CGSize(width: 100, height: 50)) == nil)
    }

    /// The core fires a drag once and a tap every time, so VoiceOver offers a drag until it played it, keeps the tap,
    /// and every activation goes through the core rather than around it.
    @Test func aVoiceOverDragFiresOnceAndATapEveryTimeThroughTheCore() {
        // Given
        let area = realArea(triggers: [
            TouchTrigger(when: .drag(from: start, to: end), action: "confirm"),
            TouchTrigger(when: .tap(start), action: "peek")
        ])
        let offeredBefore = area.accessibilityActions

        // When
        let fired = [
            area.activate(trigger: 0, time: 1),
            area.activate(trigger: 0, time: 2),
            area.activate(trigger: 1, time: 3),
            area.activate(trigger: 1, time: 4)
        ]

        // Then
        #expect(offeredBefore == [action(0, "confirm"), action(1, "peek")])
        #expect(fired == [["confirm"], [], ["peek"], ["peek"]])
        #expect(area.accessibilityActions == [action(1, "peek")])
    }

    /// Two triggers may send the same action, and VoiceOver must keep them apart: the tap stays offered, and the drag
    /// until VoiceOver played it.
    @Test func aTapDoesNotHideADragThatSendsTheSameAction() {
        // Given
        let area = realArea(triggers: [
            TouchTrigger(when: .tap(start), action: "confirm"),
            TouchTrigger(when: .drag(from: start, to: end), action: "confirm")
        ])

        // When
        let tapped = area.activate(trigger: 0, time: 1)
        let offeredAfterTap = area.accessibilityActions
        let dragged = area.activate(trigger: 1, time: 2)

        // Then
        #expect([tapped, dragged] == [["confirm"], ["confirm"]])
        #expect(offeredAfterTap == [action(0, "confirm"), action(1, "confirm")])
        #expect(area.accessibilityActions == [action(0, "confirm")])
    }
}

private let start = Region(x: 0, y: 0, width: 200, height: 1000)
private let end = Region(x: 900, y: 0, width: 100, height: 1000)

@MainActor
private func realArea(triggers: [TouchTrigger]) -> MaterialsTouchArea {
    let size = CGSize(width: 300, height: 60)
    let props = TouchProps(drag: .horizontal, trail: nil, triggers: triggers, replay: nil)
    let native = NativeTouchArea(props: props, width: size.width, height: size.height, atSeconds: 0)
    return MaterialsTouchArea(native: native, props: props, size: size)
}

private func action(_ trigger: Int, _ name: String) -> MaterialsTouchAction {
    MaterialsTouchAction(trigger: trigger, name: name)
}

private let scratch = TouchProps(drag: .any, trail: nil, triggers: [], replay: nil)
private let drag = TouchProps(drag: .horizontal, trail: nil, triggers: [], replay: nil)

private func touch(_ props: TouchProps, _ children: [RendererNode]) -> RendererNode {
    .touch(props: props, children: children)
}

private func materials() -> RendererNode {
    .materials(props: MaterialsProps(layers: [], bleed: 0), children: [])
}

@MainActor
private func makeFace(takesTouch: Bool = true) throws -> MaterialsFace {
    let gpu = try #require(GPUContext.shared)
    return MaterialsFace(
        context: .pocketCard(cardId: "card"),
        resolver: StubMaterialsResolver(),
        gpuContext: gpu,
        imageLoader: StubMaterialImageLoader(),
        noiseCache: MaterialNoiseCache(
            generate: { _ in Data([0]) },
            upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
        ),
        logger: SilentLogger(),
        baseScheduler: .shared,
        takesTouch: takesTouch,
        makeNativeTouchArea: { _, _ in StubNativeTouchArea() }
    )
}
