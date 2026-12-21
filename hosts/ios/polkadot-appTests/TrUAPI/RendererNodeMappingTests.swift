import DesignSystem
import Foundation
import PolkadotUI
import Products
import SwiftUI
import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("RendererNode mapping")
struct RendererNodeMappingTests {
    private func paddingOfBox(_ dimensions: Dimensions) throws -> EdgeInsets {
        let node = RendererNode.box(
            modifiers: [.padding(dimensions)],
            props: BoxProps(contentAlignment: nil),
            children: []
        )
        let widget = try #require(node.toWidgetNode())
        return widget.modifiers.padding
    }

    private func opacityOfBox(_ modifiers: [Modifier]) throws -> CGFloat? {
        let node = RendererNode.box(
            modifiers: modifiers,
            props: BoxProps(contentAlignment: nil),
            children: []
        )
        let widget = try #require(node.toWidgetNode())
        return widget.modifiers.opacity
    }

    @Test func opacityMapsTheCoreRangeOntoSwiftUI() throws {
        #expect(try opacityOfBox([.opacity(0)]) == 0)
        #expect(try opacityOfBox([.opacity(255)]) == 1)
        #expect(try opacityOfBox([.opacity(128)]) == CGFloat(128) / 255)
    }

    /// No modifier is fully opaque, and the view applies `?? 1` to say so.
    @Test func noOpacityModifierLeavesItUnset() throws {
        #expect(try opacityOfBox([]) == nil)
    }

    @Test func everyEdgeIsExplicit() throws {
        let padding = try paddingOfBox(Dimensions(top: 4, end: 8, bottom: 12, start: 16))

        #expect(padding.top == 4)
        #expect(padding.trailing == 8)
        #expect(padding.bottom == 12)
        #expect(padding.leading == 16)
    }

    @Test func bottomDefaultsToTopAndStartToEnd() throws {
        let padding = try paddingOfBox(Dimensions(top: 4, end: 8, bottom: nil, start: nil))

        #expect(padding.top == 4)
        #expect(padding.trailing == 8)
        #expect(padding.bottom == 4)
        #expect(padding.leading == 8)
    }

    @Test func uniformDimensionsAreUnchanged() throws {
        let padding = try paddingOfBox(Dimensions(top: 16, end: 16, bottom: 16, start: 16))

        #expect(padding.top == 16)
        #expect(padding.leading == 16)
        #expect(padding.bottom == 16)
        #expect(padding.trailing == 16)
    }

    /// A size crosses the wire as an unsigned 64-bit number. Converting one
    /// straight to `CGFloat` hands SwiftUI a value no layout can satisfy, so a
    /// product could take the card's screen down by naming a big enough number.
    /// It is drawn at a bound instead: visibly wrong, still drawing.
    @Test func sizeBeyondAnyScreenIsClampedRatherThanRefused() {
        let node = RendererNode.spacer(modifiers: [.width(UInt64.max)])

        let mapped = node.toWidgetNode()

        let width = try? #require(mapped?.modifiers.width)
        #expect(width == 100_000)
    }

    /// `fillWidth(false)` is a product saying "do not fill", which must not
    /// read the same as asking to fill.
    @Test func fillWidthAppliesOnlyWhenAskedFor() {
        let filling = RendererNode.spacer(modifiers: [.fillWidth(true)])
        let notFilling = RendererNode.spacer(modifiers: [.fillWidth(false)])

        #expect(filling.toWidgetNode()?.modifiers.fillWidth == true)
        #expect(notFilling.toWidgetNode()?.modifiers.fillWidth == false)
    }

    @Test func blendingModeIsCarried() {
        let node = RendererNode.spacer(modifiers: [.blendingMode(.multiply)])

        let mapped = node.toWidgetNode()

        #expect(mapped?.modifiers.blendingMode == .multiply)
    }

    @Test func textNodeAbsorbsItsStringChildren() {
        let node = RendererNode.text(
            modifiers: [],
            props: TextProps(style: nil, color: nil),
            children: [.string(text: "Loy"), .string(text: "alty")]
        )

        let mapped = node.toWidgetNode()

        guard case let .text(props) = mapped?.content else {
            Issue.record("expected a text node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.text == "Loyalty")
    }

    @Test func textNodeUsesTheColorTokenItNames() {
        let node = RendererNode.text(
            modifiers: [],
            props: TextProps(style: nil, color: .fgError),
            children: [.string(text: "Expired")]
        )

        let mapped = node.toWidgetNode()

        guard case let .text(props) = mapped?.content else {
            Issue.record("expected a text node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.color.rgba == Color(.fgError).rgba)
        // Guards the assertion above: the resolved values must also tell the
        // named token apart from the default the mapper falls back to.
        #expect(props.color.rgba != Color(.fgPrimary).rgba)
    }

    @Test func textNodeDrawsTheBodyStylesAndTheDefaultInTheInHouseStyles() {
        let expected: [(TrUAPIHostTypographyStyle?, PolkadotUI.LabelStyle)] = [
            (.bodyLargeRegular, .body16Regular()),
            (.bodyMediumRegular, .body14Regular()),
            (.bodySmallRegular, .caption12Regular()),
            (nil, .body16Regular())
        ]

        for (style, labelStyle) in expected {
            let node = RendererNode.text(
                modifiers: [],
                props: TextProps(style: style, color: nil),
                children: [.string(text: "Fine print")]
            )

            guard case let .text(props) = node.toWidgetNode()?.content else {
                Issue.record("expected a text node for \(String(describing: style))")
                continue
            }
            #expect(props.labelStyle.font == labelStyle.font)
            #expect(props.labelStyle.tracking == labelStyle.tracking)
            #expect(props.labelStyle.lineHeight == labelStyle.lineHeight)
        }
    }

    @Test func textNodeDrawsTheHeadlineAndTitleStylesFromTheDesignSystem() {
        let expected: [(TrUAPIHostTypographyStyle, DesignSystem.TypographyStyle)] = [
            (.headlineLarge, .headlineLarge),
            (.headlineMedium, .headlineMedium),
            (.headlineSmall, .headlineSmall),
            (.titleExtraLarge, .titleExtraLarge),
            (.titleLarge, .titleLarge),
            (.titleMediumRegular, .titleMedium)
        ]

        for (style, token) in expected {
            let node = RendererNode.text(
                modifiers: [],
                props: TextProps(style: style, color: nil),
                children: [.string(text: "Score")]
            )

            guard case let .text(props) = node.toWidgetNode()?.content else {
                Issue.record("expected a text node for \(style)")
                continue
            }
            #expect(props.labelStyle.font == UIFont.app(token))
            #expect(props.labelStyle.tracking == token.resolvedSpec.tracking)
            #expect(props.labelStyle.lineHeight == token.resolvedSpec.lineHeight)
        }
    }

    /// A box that names no alignment places its children at the top start.
    @Test func boxNodeMapsItsChildren() {
        let node = RendererNode.box(
            modifiers: [],
            props: BoxProps(contentAlignment: nil),
            children: [.spacer(modifiers: []), .spacer(modifiers: [])]
        )

        let mapped = node.toWidgetNode()

        guard case let .box(props, children) = mapped?.content else {
            Issue.record("expected a box node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(children.count == 2)
        #expect(props.alignment == .topLeading)
    }

    /// A `String` run is absorbed as its parent's text and `Nil` draws nothing,
    /// so neither becomes a child view of its own.
    @Test func containerDropsNilAndStringRuns() {
        let node = RendererNode.column(
            modifiers: [],
            props: ColumnProps(horizontalAlignment: nil, verticalArrangement: nil),
            children: [.nil, .string(text: "loose"), .spacer(modifiers: [])]
        )

        let mapped = node.toWidgetNode()

        guard case let .column(_, children) = mapped?.content else {
            Issue.record("expected a column node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(children.count == 1)
    }

    @Test func rowNodeCarriesItsAlignmentAndArrangement() {
        let node = RendererNode.row(
            modifiers: [],
            props: RowProps(verticalAlignment: .bottom, horizontalArrangement: .spaceBetween),
            children: []
        )

        let mapped = node.toWidgetNode()

        guard case let .row(props, _) = mapped?.content else {
            Issue.record("expected a row node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.alignment == .bottom)
        #expect(props.arrangement == .spaceBetween)
    }

    @Test func buttonNodeCarriesItsActionAndVariant() {
        let node = RendererNode.button(
            modifiers: [],
            props: ButtonProps(
                text: "Stamp",
                variant: .secondary,
                enabled: nil,
                loading: nil,
                clickAction: "stamp"
            ),
            children: []
        )

        let mapped = node.toWidgetNode()

        guard case let .button(props) = mapped?.content else {
            Issue.record("expected a button node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.text == "Stamp")
        #expect(props.variant == .secondary)
        #expect(props.clickAction == "stamp")
    }

    /// A product that says nothing about a button's state gets one that is
    /// pressable and not spinning, so an omitted field is never read as `false`.
    @Test func buttonNodeDefaultsToEnabledAndNotLoading() {
        let node = RendererNode.button(
            modifiers: [],
            props: ButtonProps(text: "Stamp", variant: nil, enabled: nil, loading: nil, clickAction: nil),
            children: []
        )

        let mapped = node.toWidgetNode()

        guard case let .button(props) = mapped?.content else {
            Issue.record("expected a button node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.isEnabled)
        #expect(!props.isLoading)
    }

    @Test func textFieldNodeCarriesItsValueAndChangeAction() {
        let node = RendererNode.textField(
            modifiers: [],
            props: TextFieldProps(
                text: "half",
                placeholder: "amount",
                label: "Amount",
                enabled: false,
                valueChangeAction: "edit"
            )
        )

        let mapped = node.toWidgetNode()

        guard case let .textField(props) = mapped?.content else {
            Issue.record("expected a text field node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.text == "half")
        #expect(props.placeholder == "amount")
        #expect(props.label == "Amount")
        #expect(props.valueChangeAction == "edit")
        #expect(!props.isEnabled)
    }

    /// The picture is fetched after its node is drawn, so the node has to carry
    /// the source that fetch reads, and the space its modifiers reserve has to
    /// hold before the bytes arrive, or everything around it moves when they do.
    @Test func anImageDrawsItsSourceAndKeepsItsSpace() throws {
        let image = RendererNode.image(
            modifiers: [.width(120), .height(80)],
            props: ImageProps(source: .bulletin("bafyimage"), fit: nil)
        )

        let widget = try #require(image.toWidgetNode())

        guard case let .image(props) = widget.content else {
            Issue.record("an image node should draw its source")
            return
        }
        #expect(props.source == .bulletin(cid: "bafyimage"))
        #expect(widget.modifiers.width == 120)
        #expect(widget.modifiers.height == 80)
    }

    /// A picture the host holds in an archive is named by path rather than by
    /// content, and the fit is what makes one that does not match its box
    /// usable, so both have to survive the mapping.
    @Test func imageNodeCarriesItsSourceAndFit() {
        let node = RendererNode.image(
            modifiers: [],
            props: ImageProps(source: .archive("faces/logo.png"), fit: .contain)
        )

        let mapped = node.toWidgetNode()

        guard case let .image(props) = mapped?.content else {
            Issue.record("expected an image node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.source == .archive(path: "faces/logo.png"))
        #expect(props.fit == .contain)
    }

    /// An omitted fit must not read as `.none`, which leaves the picture at
    /// whatever size it happens to be instead of the size the product asked for.
    @Test func imageNodeDefaultsToFillWhenNoFitIsNamed() {
        let node = RendererNode.image(
            modifiers: [],
            props: ImageProps(source: .bulletin("bafyreih"), fit: nil)
        )

        let mapped = node.toWidgetNode()

        guard case let .image(props) = mapped?.content else {
            Issue.record("expected an image node, got \(String(describing: mapped?.content))")
            return
        }
        #expect(props.fit == .fill)
    }

    /// Each shape the core names must draw its own outline, so a border reads
    /// the same on every host.
    @Test func borderDrawsTheShapeTheCoreNames() throws {
        let frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        let expected: [(TrUAPIHostShape, Path)] = [
            (.square, Rectangle().path(in: frame)),
            (.rounded(8), RoundedRectangle(cornerRadius: 8).path(in: frame)),
            (.circle, Capsule().path(in: frame))
        ]

        for (shape, outline) in expected {
            let node = RendererNode.box(
                modifiers: [.border(BorderStyle(width: 2, color: .fgPrimary, shape: shape))],
                props: BoxProps(contentAlignment: nil),
                children: []
            )

            let border = try #require(node.toWidgetNode()?.modifiers.border?.shape)
            #expect(border.path(in: frame) == outline, "\(shape)")
        }
    }

    @Test func materialsKeepTheirChildrenForTheHostToDraw() throws {
        let materials = RendererNode.materials(
            props: MaterialsProps(layers: [], bleed: 0),
            children: [
                .text(modifiers: [], props: TextProps(style: nil, color: nil), children: [.string(text: "kept")])
            ]
        )

        guard case let .materials(index, _, children) = try #require(materials.toWidgetNode()).content,
              case let .text(textProps) = children.first?.content
        else {
            Issue.record("a materials node should map to its own case around its children")
            return
        }
        #expect(index == 0)
        #expect(textProps.text == "kept")
    }

    /// The core reports each Materials node by its depth-first index, counting the ones inside a Text or a Button
    /// that the face does not draw. An index off by one draws one node's layers over another's children.
    @Test func materialsAreNumberedAsTheCoreNumbersThem() throws {
        let face = RendererNode.column(
            modifiers: [],
            props: ColumnProps(horizontalAlignment: nil, verticalArrangement: nil),
            children: [
                materials([.box(modifiers: [], props: BoxProps(contentAlignment: nil), children: [materials([])])]),
                .text(modifiers: [], props: TextProps(style: nil, color: nil), children: [materials([])]),
                .button(
                    modifiers: [],
                    props: ButtonProps(text: "Stamp", variant: nil, enabled: nil, loading: nil, clickAction: nil),
                    children: [materials([materials([])])]
                ),
                .row(modifiers: [], props: RowProps(verticalAlignment: nil, horizontalArrangement: nil), children: [
                    materials([])
                ])
            ]
        )

        let widget = try #require(face.toWidgetNode())

        #expect(materialsIndices(in: widget) == [0, 1, 5])
    }

    /// The layers draw this far past the node, so a bleed lost on the way draws them inside its bounds.
    @Test func aMaterialsNodeCarriesItsBleed() throws {
        // Given
        let tree = RendererNode.materials(props: MaterialsProps(layers: [], bleed: 12), children: [])

        // When
        let node = try #require(tree.toWidgetNode())

        // Then
        guard case let .materials(_, bleed, _) = node.content else {
            Issue.record("a materials node should map to its own case")
            return
        }
        #expect(bleed == 12)
    }

    /// The core keeps one state per `Touch` node, depth first, so a node drawn under another index would scratch
    /// another node's trail. A node past a limit draws its children like a box.
    @Test func touchNodesAreNumberedDepthFirstAndCarryTheCoreVerdict() throws {
        // Given
        func touch(_ drag: DragAxis, _ children: [RendererNode]) -> RendererNode {
            let tap = TouchTrigger(when: .tap(Region(x: 0, y: 0, width: 1_000, height: 1_000)), action: "flip")
            return .touch(props: TouchProps(drag: drag, trail: nil, triggers: [tap], replay: nil), children: children)
        }
        let tree = RendererNode.box(
            modifiers: [],
            props: BoxProps(contentAlignment: nil),
            children: [touch(.any, [materials([])]), touch(.horizontal, [touch(.any, [])])]
        )

        // When
        let node = try #require(tree.toWidgetNode())

        // Then
        guard case let .box(_, children) = node.content,
              case let .touch(first, firstChildren) = children.first?.content,
              case let .touch(second, secondChildren) = children.last?.content,
              case let .touch(nested, _) = secondChildren.first?.content,
              case let .materials(materialsIndex, _, _) = firstChildren.first?.content
        else {
            Issue.record("each touch node should keep its children")
            return
        }
        #expect(first == WidgetTouchNode(index: 0, drag: .any, takesTouch: true))
        #expect(second == WidgetTouchNode(index: 1, drag: .horizontal, takesTouch: true))
        #expect(nested == WidgetTouchNode(index: 2, drag: .any, takesTouch: false))
        #expect(materialsIndex == 0)
    }

    /// The face reads each node's state by these indices, so a widget node numbered otherwise than the face draws
    /// another node's layers or another node's finger.
    @Test(arguments: MappingNumberingCase.all)
    func eachWidgetNodeCarriesTheIndicesTheFaceUses(_ numberingCase: MappingNumberingCase) throws {
        // When
        let node = try #require(numberingCase.tree.toWidgetNode())

        // Then
        #expect(numberedNodes(in: node) == numberingCase.expected)
    }
}

extension RendererNodeMappingTests {
    enum NumberedNode: Equatable, Sendable {
        case materials(index: Int)
        case touch(index: UInt32, takesTouch: Bool)
    }

    struct MappingNumberingCase: Sendable, CustomTestStringConvertible {
        let testDescription: String
        let tree: RendererNode
        let expected: [NumberedNode]

        static let all = [
            MappingNumberingCase(
                testDescription: "nested Touch nodes",
                tree: touch([materials([]), touch([materials([])])]),
                expected: [
                    .touch(index: 0, takesTouch: true),
                    .materials(index: 0),
                    .touch(index: 1, takesTouch: false),
                    .materials(index: 1)
                ]
            ),
            MappingNumberingCase(
                testDescription: "a Touch node over the limit",
                tree: box([touch([materials([])]), touch([]), touch([]), touch([]), touch([materials([])])]),
                expected: [
                    .touch(index: 0, takesTouch: true),
                    .materials(index: 0),
                    .touch(index: 1, takesTouch: true),
                    .touch(index: 2, takesTouch: true),
                    .touch(index: 3, takesTouch: true),
                    .touch(index: 4, takesTouch: false),
                    .materials(index: 1)
                ]
            ),
            MappingNumberingCase(
                testDescription: "Materials nodes inside Text and Button children",
                tree: box([text([materials([])]), button([materials([])]), touch([materials([])])]),
                expected: [.touch(index: 0, takesTouch: true), .materials(index: 2)]
            ),
            MappingNumberingCase(
                testDescription: "no Touch node",
                tree: box([materials([]), materials([])]),
                expected: [.materials(index: 0), .materials(index: 1)]
            )
        ]
    }
}

private func touch(_ children: [RendererNode]) -> RendererNode {
    .touch(props: TouchProps(drag: .any, trail: nil, triggers: [], replay: nil), children: children)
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

/// The Materials and Touch nodes a widget tree draws, depth first.
private func numberedNodes(in node: CustomMessageWidgetNode) -> [RendererNodeMappingTests.NumberedNode] {
    switch node.content {
    case let .materials(index, _, children):
        [.materials(index: index)] + children.flatMap(numberedNodes(in:))
    case let .touch(touchNode, children):
        [.touch(index: touchNode.index, takesTouch: touchNode.takesTouch)] + children.flatMap(numberedNodes(in:))
    case let .box(_, children),
         let .column(_, children),
         let .row(_, children):
        children.flatMap(numberedNodes(in:))
    case .spacer,
         .text,
         .button,
         .textField,
         .image:
        []
    }
}

private func materials(_ children: [RendererNode]) -> RendererNode {
    .materials(props: MaterialsProps(layers: [], bleed: 0), children: children)
}

/// The Materials indices a widget tree draws, depth first.
private func materialsIndices(in node: CustomMessageWidgetNode) -> [Int] {
    switch node.content {
    case let .materials(index, _, children):
        [index] + children.flatMap(materialsIndices(in:))
    case let .touch(_, children),
         let .box(_, children),
         let .column(_, children),
         let .row(_, children):
        children.flatMap(materialsIndices(in:))
    case .spacer,
         .text,
         .button,
         .textField,
         .image:
        []
    }
}

private extension Color {
    /// SwiftUI `Color` is not reliably `Equatable` for asset-backed colors: two
    /// instances of the same design-system color compare unequal. Tests compare
    /// the concrete values each resolves to instead.
    var rgba: [CGFloat]? {
        let resolved = UIColor(self).resolvedColor(with: UITraitCollection(userInterfaceStyle: .dark))
        var red: CGFloat = 0
        var green: CGFloat = 0
        var blue: CGFloat = 0
        var alpha: CGFloat = 0
        guard resolved.getRed(&red, green: &green, blue: &blue, alpha: &alpha) else { return nil }
        return [red, green, blue, alpha]
    }
}

private extension PolkadotUI.LabelStyle {
    /// `LabelStyle` is not `Equatable` and its fields are internal to PolkadotUI,
    /// so what it carries is read back through its public attributes.
    var font: UIFont? {
        attributes()[.font] as? UIFont
    }

    var tracking: CGFloat? {
        attributes()[.kern] as? CGFloat
    }

    var lineHeight: CGFloat? {
        (attributes()[.paragraphStyle] as? NSParagraphStyle)?.minimumLineHeight
    }
}
