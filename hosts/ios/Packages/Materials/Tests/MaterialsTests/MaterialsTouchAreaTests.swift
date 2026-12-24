import CoreGraphics
import Foundation
import GPURendering
import Observation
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
        let kept = try #require(face.makeTouchArea(at: 0, size: size))

        // When
        face.show(.box(modifiers: [], props: BoxProps(contentAlignment: nil), children: [touch(scratch, [])]))

        // Then
        #expect(face.touchArea(at: 0, size: size) === kept)
        #expect(face.makeTouchArea(at: 0, size: size) === kept)
    }

    /// A view body looks an area up on every update, so a lookup that made one would make state during a view update.
    @Test func lookingAnAreaUpMakesNone() throws {
        // Given
        var nativeAreasMade = 0
        let face = try makeFace { nativeAreasMade += 1 }
        let size = CGSize(width: 100, height: 50)
        face.show(touch(scratch, [materials()]))

        // When
        let lookedUpBefore = face.touchArea(at: 0, size: size)
        let made = face.makeTouchArea(at: 0, size: size)
        let lookedUpAfter = face.touchArea(at: 0, size: size)

        // Then
        #expect(lookedUpBefore == nil)
        #expect(made != nil)
        #expect(lookedUpAfter === made)
        #expect(nativeAreasMade == 1)
    }

    /// The Touch node view makes an area again when its lookup comes back empty, so a new size or new props must
    /// empty it.
    @Test func aTouchNodeWithNewPropsOrANewSizeStartsAgain() throws {
        // Given
        let face = try makeFace()
        let size = CGSize(width: 100, height: 50)
        let newSize = CGSize(width: 120, height: 50)
        face.show(touch(scratch, []))
        let first = try #require(face.makeTouchArea(at: 0, size: size))

        // When
        let lookedUpResized = face.touchArea(at: 0, size: newSize)
        let resized = face.makeTouchArea(at: 0, size: newSize)
        face.show(touch(drag, []))
        let lookedUpRestyled = face.touchArea(at: 0, size: newSize)
        let restyled = face.makeTouchArea(at: 0, size: newSize)

        // Then
        #expect(lookedUpResized == nil)
        #expect(resized !== first)
        #expect(lookedUpRestyled == nil)
        #expect(restyled !== resized)
    }

    /// A Materials node must not draw the trail of the Touch node's old props until the new one is laid out.
    @Test func aTouchNodeWithNewPropsDropsItsAreaUntilItIsLaidOutAgain() throws {
        // Given
        let face = try makeFace()
        face.show(touch(scratch, [materials()]))
        let first = try #require(face.makeTouchArea(at: 0, size: CGSize(width: 100, height: 50)))
        let readBefore = face.touchArea(forNode: 0)

        // When
        face.show(touch(drag, [materials()]))

        // Then
        #expect(readBefore === first)
        #expect(face.touchArea(forNode: 0) == nil)
    }

    /// The Touch node view makes the area outside the view update, and the Materials nodes inside it read the area
    /// through observation alone.
    @Test func aMaterialsNodeIsToldWhenItsTouchAreaIsMade() async throws {
        // Given
        let face = try makeFace()
        face.show(touch(scratch, [materials()]))
        let (changes, signal) = AsyncStream.makeStream(of: Void.self)
        withObservationTracking { _ = face.touchArea(forNode: 0) } onChange: { signal.yield() }

        // When
        let made = face.makeTouchArea(at: 0, size: CGSize(width: 100, height: 50))
        signal.finish()

        // Then
        var told = false
        for await _ in changes {
            told = true
        }
        #expect(told)
        #expect(face.touchArea(forNode: 0) === made)
    }

    /// Every Touch node and Materials node view of the face reads the areas, so a tree that keeps them all must not
    /// update those views.
    @Test func aMaterialsNodeIsNotToldWhenANewTreeKeepsItsTouchArea() async throws {
        // Given
        let face = try makeFace()
        face.show(touch(scratch, [materials()]))
        let made = try #require(face.makeTouchArea(at: 0, size: CGSize(width: 100, height: 50)))
        let (changes, signal) = AsyncStream.makeStream(of: Void.self)
        withObservationTracking { _ = face.touchArea(forNode: 0) } onChange: { signal.yield() }

        // When
        face.show(touch(scratch, [materials(), materials()]))
        signal.finish()

        // Then
        var told = false
        for await _ in changes {
            told = true
        }
        #expect(!told)
        #expect(face.touchArea(forNode: 0) === made)
    }

    @Test func aMaterialsNodeFindsTheTouchNodeAroundIt() {
        // Given
        let tree = RendererNode.box(
            modifiers: [],
            props: BoxProps(contentAlignment: nil),
            children: [materials(), touch(scratch, [materials(), touch(scratch, [materials()])])]
        )

        // When
        let numbering = MaterialsNumbering(tree: tree)

        // Then
        #expect(numbering.enclosingTouch == [1: 0, 2: 0])
        #expect(numbering.touchProps == [scratch, nil])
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
        let outer = try #require(face.makeTouchArea(at: 0, size: CGSize(width: 100, height: 50)))

        // Then
        #expect(face.makeTouchArea(at: 1, size: CGSize(width: 100, height: 50)) == nil)
        #expect(face.touchArea(forNode: 0) === outer)
    }

    /// The core numbers both kinds depth first, counting the Materials nodes inside Text and Button children, and
    /// lets an outer Touch node within the tree's limit take touch. A Materials node that reads another node's area
    /// draws another node's finger.
    @Test(arguments: NumberingCase.all)
    func eachMaterialsNodeReadsTheTouchNodeTheCoreDecides(_ numberingCase: NumberingCase) throws {
        // Given
        let face = try makeFace()
        let size = CGSize(width: 100, height: 50)
        face.show(numberingCase.tree)

        // When
        let areas = numberingCase.expected.takesTouch.indices.map { face.makeTouchArea(at: $0, size: size) }
        let readTouch = numberingCase.expected.readTouch.indices.map { node in
            face.touchArea(forNode: node).flatMap { read in areas.firstIndex { $0 === read } }
        }

        // Then
        #expect(FaceNumbering(takesTouch: areas.map { $0 != nil }, readTouch: readTouch) == numberingCase.expected)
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
        var nativeAreasMade = 0
        let face = try makeFace(takesTouch: false) { nativeAreasMade += 1 }

        // When
        face.show(touch(scratch, [materials()]))

        // Then
        #expect(face.makeTouchArea(at: 0, size: CGSize(width: 100, height: 50)) == nil)
        #expect(nativeAreasMade == 0)
    }

    /// The core fires a drag once and a tap every time, so VoiceOver offers a drag until it played it, keeps the tap,
    /// and every activation goes through the core rather than around it.
    @Test func aVoiceOverDragFiresOnceAndATapEveryTimeThroughTheCore() {
        // Given
        let area = realArea(triggers: [
            TouchTrigger(when: .drag(from: start, to: end), action: "confirm"),
            TouchTrigger(when: .tap(start), action: "peek")
        ])
        let offeredBefore = offered(by: area)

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
        #expect(offered(by: area) == [action(1, "peek")])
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
        let offeredAfterTap = offered(by: area)
        let dragged = area.activate(trigger: 1, time: 2)

        // Then
        #expect([tapped, dragged] == [["confirm"], ["confirm"]])
        #expect(offeredAfterTap == [action(0, "confirm"), action(1, "confirm")])
        #expect(offered(by: area) == [action(0, "confirm")])
    }

    /// VoiceOver gets one action per trigger it can play. A trail cannot be played as one action, so it is never
    /// offered, while a tap beside it still is.
    @Test func voiceOverOffersATapButNeverATrail() {
        // Given
        let area = realArea(
            triggers: [
                TouchTrigger(when: .trailCovers(600), action: "reveal"),
                TouchTrigger(when: .tap(start), action: "peek")
            ],
            trail: TrailProps(radius: 20)
        )

        // When
        let offeredTriggers = offered(by: area)

        // Then
        #expect(offeredTriggers == [action(1, "peek")])
    }
}

private let start = Region(x: 0, y: 0, width: 200, height: 1_000)
private let end = Region(x: 900, y: 0, width: 100, height: 1_000)

@MainActor
private func realArea(triggers: [TouchTrigger], trail: TrailProps? = nil) -> MaterialsTouchArea {
    let size = CGSize(width: 300, height: 60)
    let props = TouchProps(drag: .horizontal, trail: trail, triggers: triggers, replay: nil)
    let native = NativeTouchArea(props: props, width: size.width, height: size.height, atSeconds: 0)
    return MaterialsTouchArea(native: native, props: props, size: size)
}

private struct OfferedTrigger: Equatable {
    let trigger: Int
    let action: String
}

@MainActor
private func offered(by area: MaterialsTouchArea) -> [OfferedTrigger] {
    area.offeredTriggers.map { OfferedTrigger(trigger: $0.trigger, action: $0.action) }
}

private func action(_ trigger: Int, _ name: String) -> OfferedTrigger {
    OfferedTrigger(trigger: trigger, action: name)
}

private let scratch = TouchProps(drag: .any, trail: nil, triggers: [], replay: nil)
private let drag = TouchProps(drag: .horizontal, trail: nil, triggers: [], replay: nil)

private func touch(_ props: TouchProps, _ children: [RendererNode]) -> RendererNode {
    .touch(props: props, children: children)
}

private func materials() -> RendererNode {
    .materials(props: MaterialsProps(layers: [], bleed: 0), children: [])
}

extension MaterialsTouchAreaTests {
    struct FaceNumbering: Equatable, Sendable {
        /// By Touch index, whether the node hands out an area.
        let takesTouch: [Bool]
        /// By Materials index, the Touch node whose area the node reads.
        let readTouch: [Int?]
    }

    struct NumberingCase: Sendable, CustomTestStringConvertible {
        let testDescription: String
        let tree: RendererNode
        let expected: FaceNumbering

        static let all = [
            NumberingCase(
                testDescription: "nested Touch nodes",
                tree: touch(scratch, [materials(), touch(scratch, [materials()])]),
                expected: FaceNumbering(takesTouch: [true, false], readTouch: [0, 0])
            ),
            NumberingCase(
                testDescription: "a Touch node over the limit",
                tree: box([
                    touch(scratch, [materials()]),
                    touch(scratch, []),
                    touch(scratch, []),
                    touch(scratch, []),
                    touch(scratch, [materials()])
                ]),
                expected: FaceNumbering(takesTouch: [true, true, true, true, false], readTouch: [0, nil])
            ),
            NumberingCase(
                testDescription: "Materials nodes inside Text and Button children",
                tree: box([text([materials()]), button([materials()]), touch(scratch, [materials()])]),
                expected: FaceNumbering(takesTouch: [true], readTouch: [nil, nil, 0])
            ),
            NumberingCase(
                testDescription: "no Touch node",
                tree: box([materials(), materials()]),
                expected: FaceNumbering(takesTouch: [], readTouch: [nil, nil])
            )
        ]
    }
}

private func box(_ children: [RendererNode]) -> RendererNode {
    .box(modifiers: [], props: BoxProps(contentAlignment: nil), children: children)
}

private func text(_ children: [RendererNode]) -> RendererNode {
    .text(modifiers: [], props: TextProps(style: nil, color: nil), children: children)
}

private func button(_ children: [RendererNode]) -> RendererNode {
    .button(
        modifiers: [],
        props: ButtonProps(text: "Stamp", variant: nil, enabled: nil, loading: nil, clickAction: nil),
        children: children
    )
}

@MainActor
private func makeFace(
    takesTouch: Bool = true,
    onNativeAreaMade: @escaping @MainActor () -> Void = {}
) throws -> MaterialsFace {
    let gpu = try #require(GPUContext.shared)
    return MaterialsFace(
        context: .pocketCard(cardId: "card"),
        resolver: StubMaterialsResolver(),
        gpuContext: gpu,
        imageLoader: StubMaterialImageLoader(),
        textureCache: MaterialTextureCache(),
        noiseCache: MaterialNoiseCache(
            generate: { _ in Data([0]) },
            upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
        ),
        logger: SilentLogger(),
        baseScheduler: .shared,
        takesTouch: takesTouch,
        makeNativeTouchArea: { _, _ in
            onNativeAreaMade()
            return StubNativeTouchArea()
        }
    )
}
