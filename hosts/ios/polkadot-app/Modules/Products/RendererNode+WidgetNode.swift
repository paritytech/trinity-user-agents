import DesignSystem
import TrUAPIHost
import PolkadotUI
import SwiftUI

extension RendererNode {
    func toWidgetNode() -> CustomMessageWidgetNode? {
        var materialsCounter = MaterialsNodeCounter(takesTouch: rendererTouchNodes(tree: self))
        return toWidgetNode(materialsCounter: &materialsCounter)
    }
}

/// Numbers Materials nodes as the core does: depth first, each node before its children, children in order, and
/// counting the ones inside a Text or a Button that the face does not draw. Touch nodes are numbered the same way
/// among themselves.
private struct MaterialsNodeCounter {
    private var next = 0
    private var nextTouch: UInt32 = 0
    private let takesTouch: [Bool]

    init(takesTouch: [Bool]) {
        self.takesTouch = takesTouch
    }

    mutating func take() -> Int {
        defer { next += 1 }
        return next
    }

    /// The next Touch node, and whether the core lets it take touch.
    mutating func takeTouch() -> (index: UInt32, takesTouch: Bool) {
        defer { nextTouch += 1 }
        return (nextTouch, takesTouch[safe: Int(nextTouch)] ?? false)
    }

    mutating func skip(_ nodes: [RendererNode]) {
        for node in nodes {
            switch node {
            case let .materials(_, children):
                next += 1
                skip(children)
            case let .touch(_, children):
                nextTouch += 1
                skip(children)
            case let .gesture(_, _, children),
                 let .box(_, _, children),
                 let .column(_, _, children),
                 let .row(_, _, children),
                 let .text(_, _, children),
                 let .button(_, _, children):
                skip(children)
            case .nil,
                 .string,
                 .image,
                 .spacer,
                 .textField,
                 .setOffset,
                 .extendMask:
                continue
            }
        }
    }
}

private extension RendererNode {
    func toWidgetNode(materialsCounter: inout MaterialsNodeCounter) -> CustomMessageWidgetNode? {
        switch self {
        case .nil,
             .string,
             .image,
             .spacer,
             .textField,
             .setOffset,
             .extendMask:
            return leafWidgetNode()

        case let .gesture(modifiers, props, children):
            return CustomMessageWidgetNode(
                content: .gesture(
                    props.nodeProps,
                    children: children.widgetNodes(materialsCounter: &materialsCounter)
                ),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .text(_, _, children),
             let .button(_, _, children):
            materialsCounter.skip(children)
            return leafWidgetNode()

        case let .materials(props, children):
            let index = materialsCounter.take()
            return CustomMessageWidgetNode(
                content: .materials(
                    index: index,
                    bleed: CGFloat(props.bleed),
                    children: children.widgetNodes(materialsCounter: &materialsCounter)
                ),
                modifiers: .empty
            )

        case let .touch(props, children):
            let (index, takesTouch) = materialsCounter.takeTouch()
            return CustomMessageWidgetNode(
                content: .touch(
                    WidgetTouchNode(
                        index: index,
                        drag: props.drag == .horizontal ? .horizontal : .any,
                        takesTouch: takesTouch
                    ),
                    children: children.widgetNodes(materialsCounter: &materialsCounter)
                ),
                modifiers: .empty
            )

        case let .box(modifiers, props, children):
            let boxProps = props.contentAlignment.map {
                CustomMessageWidgetNode.BoxProps(alignment: $0.swiftUIAlignment)
            }
            return CustomMessageWidgetNode(
                content: .box(boxProps ?? .init(), children: children.widgetNodes(materialsCounter: &materialsCounter)),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .column(modifiers, props, children):
            let alignment = props.horizontalAlignment.map(\.swiftUIAlignment) ?? .leading
            let arrangement = props.verticalArrangement?.nodeArrangement ?? .start
            return CustomMessageWidgetNode(
                content: .column(
                    .init(alignment: alignment, arrangement: arrangement),
                    children: children.widgetNodes(materialsCounter: &materialsCounter)
                ),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .row(modifiers, props, children):
            let alignment = props.verticalAlignment.map(\.swiftUIAlignment) ?? .top
            let arrangement = props.horizontalArrangement?.nodeArrangement ?? .start
            return CustomMessageWidgetNode(
                content: .row(
                    .init(alignment: alignment, arrangement: arrangement),
                    children: children.widgetNodes(materialsCounter: &materialsCounter)
                ),
                modifiers: modifiers.toNodeModifiers()
            )
        }
    }
}

private extension RendererNode {
    /// Nodes that draw themselves, with no children to lay out.
    func leafWidgetNode() -> CustomMessageWidgetNode? {
        switch self {
        case .nil,
             .string,
             .setOffset,
             .extendMask:
            // Offset and mask updates are stream items, not part of a tree: inside one they draw nothing.
            return nil

        case let .image(modifiers, props):
            // An image this host cannot draw keeps the size its modifiers give it.
            return CustomMessageWidgetNode(
                content: props.nodeProps.map { .image($0) } ?? .box(.init(), children: []),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .spacer(modifiers):
            return CustomMessageWidgetNode(
                content: .spacer,
                modifiers: modifiers.toNodeModifiers()
            )

        case let .text(modifiers, props, children):
            let text = children.compactMap { child -> String? in
                if case let .string(value) = child { return value }
                return nil
            }
            .joined()
            let labelStyle = props.style?.labelStyle ?? .body16Regular()
            let color = (props.color ?? .fgPrimary).color
            return CustomMessageWidgetNode(
                content: .text(.init(text: text, labelStyle: labelStyle, color: color)),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .button(modifiers, props, _):
            return CustomMessageWidgetNode(
                content: .button(.init(
                    text: props.text,
                    variant: props.variant?.nodeVariant ?? .primary,
                    isEnabled: props.enabled ?? true,
                    isLoading: props.loading ?? false,
                    clickAction: props.clickAction
                )),
                modifiers: modifiers.toNodeModifiers()
            )

        case let .textField(modifiers, props):
            return CustomMessageWidgetNode(
                content: .textField(.init(
                    text: props.text,
                    placeholder: props.placeholder,
                    label: props.label,
                    isEnabled: props.enabled ?? true,
                    valueChangeAction: props.valueChangeAction
                )),
                modifiers: modifiers.toNodeModifiers()
            )

        case .gesture,
             .box,
             .column,
             .row,
             .materials,
             .touch:
            return nil
        }
    }
}

private extension [RendererNode] {
    /// The children that draw: a node that does not draw leaves no place among them.
    func widgetNodes(materialsCounter: inout MaterialsNodeCounter) -> [CustomMessageWidgetNode] {
        compactMap { $0.toWidgetNode(materialsCounter: &materialsCounter) }
    }
}

private extension [Modifier] {
    // swiftlint:disable:next cyclomatic_complexity
    func toNodeModifiers() -> CustomMessageWidgetNode.Modifiers {
        var padding = EdgeInsets()
        var margin = EdgeInsets()
        var background: CustomMessageWidgetNode.Background?
        var border: CustomMessageWidgetNode.Border?
        var width: CGFloat?
        var height: CGFloat?
        var minWidth: CGFloat?
        var minHeight: CGFloat?
        var fillWidth = false
        var fillHeight = false
        var opacity: CGFloat?
        var blendingMode: BlendMode?
        var style = NodeStyleByValue()
        var mask: CustomMessageWidgetNode.Mask?

        for modifier in self {
            switch modifier {
            case let .padding(dimensions):
                padding = dimensions.edgeInsets
            case let .margin(dimensions):
                margin = dimensions.edgeInsets
            case let .background(value):
                background = CustomMessageWidgetNode.Background(
                    color: value.color.color,
                    shape: value.shape?.anyShape
                )
            case let .border(style):
                border = CustomMessageWidgetNode.Border(
                    color: style.color.color,
                    width: CGFloat(style.width),
                    shape: style.shape?.anyShape
                )
            case let .width(value):
                width = value.drawableLength
            case let .height(value):
                height = value.drawableLength
            case let .minWidth(value):
                minWidth = value.drawableLength
            case let .minHeight(value):
                minHeight = value.drawableLength
            case let .fillWidth(enabled):
                fillWidth = enabled
            case let .fillHeight(enabled):
                fillHeight = enabled
            case let .opacity(value):
                // The core sends 0-255, SwiftUI takes 0-1.
                opacity = CGFloat(value) / 255
            case let .blendingMode(mode):
                blendingMode = mode.blendMode
            case let .fill(value):
                background = CustomMessageWidgetNode.Background(
                    color: Color(rgba: value.color),
                    shape: value.shape?.anyShape
                )
            case .shadow,
                 .translate,
                 .font,
                 .fadeWithPan,
                 .shimmer,
                 .spin,
                 .exitFade:
                style.take(modifier)
            case let .mask(value):
                mask = value.widgetMask
            }
        }

        return CustomMessageWidgetNode.Modifiers(
            padding: padding,
            margin: margin,
            background: background,
            border: border,
            width: width,
            height: height,
            minWidth: minWidth,
            minHeight: minHeight,
            fillWidth: fillWidth,
            fillHeight: fillHeight,
            opacity: opacity,
            blendingMode: blendingMode,
            shadow: style.shadow,
            translate: style.translate,
            font: style.font,
            panFade: style.panFade,
            shimmer: style.shimmer,
            spinPeriod: style.spinPeriod,
            exitFade: style.exitFade,
            mask: mask
        )
    }
}

extension Size {
    /// Two orders of magnitude past the longest edge of any device. The decoder
    /// already refuses a size the protocol forbids, so anything still this large
    /// is within the protocol and simply undrawable, and a length SwiftUI cannot
    /// lay out would take the whole face down with it.
    static let maxDrawable: Size = 100_000

    var drawableLength: CGFloat { CGFloat(Swift.min(self, Self.maxDrawable)) }
}

private extension Dimensions {
    /// Wire order is `(top, end, bottom, start)`; `bottom` defaults to `top` and
    /// `start` to `end`.
    var edgeInsets: EdgeInsets {
        EdgeInsets(
            top: top.drawableLength,
            leading: (start ?? end).drawableLength,
            bottom: (bottom ?? top).drawableLength,
            trailing: end.drawableLength
        )
    }
}

// MARK: - Design tokens

private extension ColorToken {
    var color: Color {
        switch self {
        case .fgPrimary: Color(.fgPrimary)
        case .fgSecondary: Color(.fgSecondary)
        case .fgTertiary: Color(.fgTertiary)
        case .bgSurfaceMain: Color(.bgSurfaceMain)
        case .bgSurfaceContainer: Color(.bgSurfaceContainer)
        case .bgSurfaceNested: Color(.bgSurfaceNested)
        case .fgSuccess: Color(.fgSuccess)
        case .fgError: Color(.fgError)
        case .fgWarning: Color(.fgWarning)
        }
    }
}

private extension TrUAPIHostShape {
    var anyShape: AnyShape {
        switch self {
        case let .rounded(radius): AnyShape(RoundedRectangle(cornerRadius: CGFloat(radius)))
        case .square: AnyShape(Rectangle())
        case .circle: AnyShape(Capsule())
        }
    }
}

private extension TrUAPIHostTypographyStyle {
    var labelStyle: PolkadotUI.LabelStyle {
        switch self {
        case .headlineLarge: .init(typography: .headlineLarge)
        case .headlineMedium: .init(typography: .headlineMedium)
        case .headlineSmall: .init(typography: .headlineSmall)
        case .titleExtraLarge: .init(typography: .titleExtraLarge)
        case .titleLarge: .init(typography: .titleLarge)
        case .titleMediumRegular: .init(typography: .titleMedium)
        case .bodyLargeRegular: .body16Regular()
        case .bodyMediumRegular: .body14Regular()
        case .bodySmallRegular: .caption12Regular()
        case .bodyMediumMedium: .body14Medium()
        }
    }
}

private extension ButtonVariant {
    var nodeVariant: CustomMessageWidgetNode.ButtonVariant {
        switch self {
        case .primary: .primary
        case .secondary: .secondary
        case .text: .text
        }
    }
}

private extension Arrangement {
    var nodeArrangement: CustomMessageWidgetNode.Arrangement {
        switch self {
        case .start: .start
        case .end: .end
        case .center: .center
        case .spaceBetween: .spaceBetween
        case .spaceAround: .spaceAround
        case .spaceEvenly: .spaceEvenly
        }
    }
}

private extension ContentAlignment {
    var swiftUIAlignment: Alignment {
        switch self {
        case .topStart: .topLeading
        case .topCenter: .top
        case .topEnd: .topTrailing
        case .centerStart: .leading
        case .center: .center
        case .centerEnd: .trailing
        case .bottomStart: .bottomLeading
        case .bottomCenter: .bottom
        case .bottomEnd: .bottomTrailing
        }
    }
}

private extension TrUAPIHostHorizontalAlignment {
    var swiftUIAlignment: SwiftUI.HorizontalAlignment {
        switch self {
        case .start: .leading
        case .center: .center
        case .end: .trailing
        }
    }
}

private extension TrUAPIHostVerticalAlignment {
    var swiftUIAlignment: SwiftUI.VerticalAlignment {
        switch self {
        case .top: .top
        case .center: .center
        case .bottom: .bottom
        }
    }
}

private extension ImageProps {
    var nodeProps: CustomMessageWidgetNode.ImageProps? {
        let nodeSource: CustomMessageWidgetNode.ImageSource
        switch source {
        case let .bulletin(cid): nodeSource = .bulletin(cid: cid)
        case let .archive(path): nodeSource = .archive(path: path)
        case .inline: return nil
        }
        // Unwrapped first on purpose: in a switch over an optional fit, `.none`
        // binds to `Optional.none` and the fit of that same name is never
        // matched, which the compiler reports as a non-exhaustive switch.
        let nodeFit: CustomMessageWidgetNode.ImageFit =
            if let fit {
                switch fit {
                case .none: .none
                case .fill: .fill
                case .cover: .cover
                case .contain: .contain
                case .scaleDown: .scaleDown
                }
            } else {
                .fill
            }
        return .init(source: nodeSource, fit: nodeFit)
    }
}

private extension BlendingMode {
    var blendMode: BlendMode {
        switch self {
        case .normal: .normal
        case .multiply: .multiply
        case .screen: .screen
        case .overlay: .overlay
        case .darken: .darken
        case .lighten: .lighten
        case .colorDodge: .colorDodge
        case .colorBurn: .colorBurn
        case .hardLight: .hardLight
        case .softLight: .softLight
        case .difference: .difference
        case .exclusion: .exclusion
        case .hue: .hue
        case .saturation: .saturation
        case .color: .color
        case .luminosity: .luminosity
        }
    }
}
