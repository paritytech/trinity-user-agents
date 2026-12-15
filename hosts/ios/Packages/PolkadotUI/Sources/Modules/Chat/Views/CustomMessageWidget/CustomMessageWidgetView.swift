import SwiftUI
import UIKit
import DesignSystem

// MARK: - Action Handler

public typealias WidgetActionHandler = (String, Data?) -> Void

/// Loads the picture an image node names. A source names a product archive
/// path or a Bulletin CID, which only the host can fetch, so the renderer asks
/// for the picture rather than knowing where it lives. Nil means it could not
/// be loaded.
///
/// A named type rather than a function typealias, because the resolver is held
/// in the environment and read from a view body. A bare function value carries
/// the isolation of wherever it was formed, which the environment then has to
/// convert away.
public struct WidgetImageResolver: Sendable {
    private let load: @Sendable (CustomMessageWidgetNode.ImageSource) async -> UIImage?

    public init(_ load: @escaping @Sendable (CustomMessageWidgetNode.ImageSource) async -> UIImage?) {
        self.load = load
    }

    public func callAsFunction(_ source: CustomMessageWidgetNode.ImageSource) async -> UIImage? {
        await load(source)
    }
}

/// Draws a Materials node in place of its children. It is handed the node's index in the face, its children laid
/// out as they draw on their own, which is also how the node draws without a drawer, and a `WidgetMaterialsChildren`
/// that changes whenever their pictures change. Each image among the children reports its picture to the node's
/// board, so a snapshot of them shows every image as the card does.
public struct WidgetMaterialsDrawer: Sendable {
    public typealias Draw = @MainActor @Sendable (
        _ index: Int,
        _ bleed: CGFloat,
        _ children: AnyView,
        _ state: WidgetMaterialsChildren
    ) -> AnyView

    private let draw: Draw

    public init(_ draw: @escaping Draw) {
        self.draw = draw
    }

    @MainActor
    public func callAsFunction(
        _ index: Int,
        bleed: CGFloat,
        _ children: AnyView,
        state: WidgetMaterialsChildren
    ) -> AnyView {
        draw(index, bleed, children, state)
    }
}

/// What a Materials node's children look like now. `revision` changes whenever their pictures change or a child asks
/// for a new Base, which takes a new snapshot of them. `isSettled` is true once every image among them has a picture,
/// including one held from its last load while it loads again. `isLoading` is true while an image among the live
/// children is loading; the Base waits for it.
public struct WidgetMaterialsChildren: Equatable, Sendable {
    public let revision: Int
    public let isSettled: Bool
    public let isLoading: Bool
}

/// What an image node shows for its source: nothing yet, the picture, or a failure.
enum Picture: Equatable {
    case loading
    case loaded(UIImage)
    case unavailable
}

typealias WidgetPictures = [CustomMessageWidgetNode.ImageSource: Picture]

extension EnvironmentValues {
    @Entry var widgetActionHandler: WidgetActionHandler? = nil
    @Entry var widgetImageResolver: WidgetImageResolver? = nil
    @Entry var widgetMaterialsDrawer: WidgetMaterialsDrawer? = nil
    @Entry var widgetTouchAreas: WidgetTouchAreas? = nil
}

// MARK: - Public Entry Point

public struct CustomMessageWidgetView: View {
    let node: CustomMessageWidgetNode
    var onAction: WidgetActionHandler?
    var resolveImage: WidgetImageResolver?
    var materialsDrawer: WidgetMaterialsDrawer?
    var touchAreas: WidgetTouchAreas?

    /// Without a `materialsDrawer`, every Materials node draws as its children alone. Without `touchAreas`, every
    /// Touch node draws as its children alone.
    public init(
        node: CustomMessageWidgetNode,
        onAction: WidgetActionHandler? = nil,
        resolveImage: WidgetImageResolver?,
        materialsDrawer: WidgetMaterialsDrawer? = nil,
        touchAreas: WidgetTouchAreas? = nil
    ) {
        self.node = node
        self.onAction = onAction
        self.resolveImage = resolveImage
        self.materialsDrawer = materialsDrawer
        self.touchAreas = touchAreas
    }

    public var body: some View {
        WidgetNodeContent(node: node)
            .environment(\.widgetActionHandler, onAction)
            .environment(\.widgetImageResolver, resolveImage)
            .environment(\.widgetMaterialsDrawer, materialsDrawer)
            .environment(\.widgetTouchAreas, touchAreas)
            .overlayPreferenceValue(WidgetLiftedSurfacesKey.self) { surfaces in
                if !surfaces.isEmpty {
                    WidgetLiftedSurfacesView(surfaces: surfaces)
                }
            }
    }
}

// MARK: - Recursive Dispatcher

private struct WidgetNodeContent: View {
    let node: CustomMessageWidgetNode

    var body: some View {
        switch node.content {
        case let .box(props, children):
            NodeBoxView(props: props, children: children, modifiers: node.modifiers)
        case let .column(props, children):
            NodeColumnView(props: props, children: children, modifiers: node.modifiers)
        case let .row(props, children):
            NodeRowView(props: props, children: children, modifiers: node.modifiers)
        case .spacer:
            Spacer(minLength: 0)
                .applyWidgetNodeModifiers(node.modifiers)
        case let .text(props):
            NodeTextView(props: props, modifiers: node.modifiers)
        case let .button(props):
            NodeButtonView(props: props, modifiers: node.modifiers)
        case let .textField(props):
            NodeTextFieldView(props: props, modifiers: node.modifiers)
        case let .image(props):
            NodeImageView(props: props, modifiers: node.modifiers)
        case let .gesture(props, children):
            NodeGestureView(
                props: props,
                modifiers: node.modifiers,
                childBase: children.first?.modifiers.margin.leading ?? 0
            ) {
                ZStack(alignment: .leading) {
                    ForEach(Array(children.enumerated()), id: \.offset) { _, child in
                        WidgetNodeContent(node: child)
                    }
                }
            }
        case let .materials(index, bleed, children):
            NodeMaterialsView(index: index, bleed: bleed, children: children)
        case let .touch(touch, children):
            TouchNodeView(node: touch) {
                NodeBoxView(props: .init(), children: children, modifiers: .empty)
            }
        }
    }
}

// MARK: - Box

struct NodeBoxView: View {
    let props: CustomMessageWidgetNode.BoxProps
    let children: [CustomMessageWidgetNode]
    let modifiers: CustomMessageWidgetNode.Modifiers

    var body: some View {
        ZStack(alignment: props.alignment) {
            ForEach(children.indices, id: \.self) { index in
                WidgetNodeContent(node: children[index])
            }
        }
        .applyWidgetNodeModifiers(modifiers, alignment: props.alignment)
    }
}

// MARK: - Column

private struct NodeColumnView: View {
    let props: CustomMessageWidgetNode.ColumnProps
    let children: [CustomMessageWidgetNode]
    let modifiers: CustomMessageWidgetNode.Modifiers

    var body: some View {
        if modifiers.hasWidthConstraint {
            columnContent
                .applyWidgetNodeModifiers(modifiers, alignment: fillAlignment)
        } else {
            ViewThatFits(in: .horizontal) {
                columnContent
                    .fixedSize(horizontal: true, vertical: false)
                    .applyWidgetNodeModifiers(modifiers, alignment: fillAlignment)
                columnContent
                    .applyWidgetNodeModifiers(modifiers, alignment: fillAlignment)
            }
        }
    }

    private var fillAlignment: Alignment {
        Alignment(horizontal: props.alignment, vertical: .top)
    }

    private var columnContent: some View {
        VStack(alignment: props.alignment, spacing: 0) {
            ArrangedChildren(
                children: children,
                arrangement: modifiers.hasOwnHeight ? props.arrangement : .start
            )
        }
    }
}

// MARK: - Row

private struct NodeRowView: View {
    let props: CustomMessageWidgetNode.RowProps
    let children: [CustomMessageWidgetNode]
    let modifiers: CustomMessageWidgetNode.Modifiers

    var body: some View {
        HStack(alignment: props.alignment, spacing: 0) {
            ArrangedChildren(
                children: children,
                arrangement: modifiers.hasOwnWidth ? props.arrangement : .start
            )
        }
        .fixedSize(
            horizontal: false,
            vertical: !modifiers.hasHeightConstraint
        )
        .applyWidgetNodeModifiers(modifiers, alignment: Alignment(horizontal: .leading, vertical: props.alignment))
    }
}

// MARK: - Arrangement

private struct ArrangedChildren: View {
    let children: [CustomMessageWidgetNode]
    let arrangement: CustomMessageWidgetNode.Arrangement

    var body: some View {
        switch arrangement {
        case .start:
            childrenContent
        case .end:
            Spacer(minLength: 0)
            childrenContent
        case .center:
            Spacer(minLength: 0)
            childrenContent
            Spacer(minLength: 0)
        case .spaceBetween:
            ForEach(children.indices, id: \.self) { index in
                WidgetNodeContent(node: children[index])
                if index < children.count - 1 {
                    Spacer(minLength: 0)
                }
            }
        case .spaceAround:
            // Two spacers between neighbours and one at each end: half a gap at the ends.
            ForEach(children.indices, id: \.self) { index in
                Spacer(minLength: 0)
                WidgetNodeContent(node: children[index])
                Spacer(minLength: 0)
            }
        case .spaceEvenly:
            ForEach(children.indices, id: \.self) { index in
                if index == 0 { Spacer(minLength: 0) }
                WidgetNodeContent(node: children[index])
                Spacer(minLength: 0)
            }
        }
    }

    private var childrenContent: some View {
        ForEach(children.indices, id: \.self) { index in
            WidgetNodeContent(node: children[index])
        }
    }
}

// MARK: - Text

private struct NodeTextView: View {
    let props: CustomMessageWidgetNode.TextProps
    let modifiers: CustomMessageWidgetNode.Modifiers

    var body: some View {
        if let font = modifiers.font {
            ValueFontText(text: props.text, font: font, shimmer: modifiers.shimmer)
                .applyWidgetNodeModifiers(modifiers, alignment: .leading)
        } else {
            Text(props.text)
                .textStyle(props.labelStyle)
                .foregroundStyle(props.color)
                .applyWidgetNodeModifiers(modifiers)
        }
    }
}

// MARK: - Button

private struct NodeButtonView: View {
    let props: CustomMessageWidgetNode.ButtonProps
    let modifiers: CustomMessageWidgetNode.Modifiers
    @Environment(\.widgetActionHandler) private var actionHandler

    var body: some View {
        LoadableButton(
            isLoading: props.isLoading,
            isEnabled: props.isEnabled
        ) {
            if let actionId = props.clickAction {
                actionHandler?(actionId, nil)
            }
        } label: {
            // Material's content padding, as on Android.
            Text(props.text)
                .padding(.horizontal, 24)
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(buttonStyle(for: props.variant))
        .applyWidgetNodeModifiers(modifiers)
    }

    private func buttonStyle(for variant: CustomMessageWidgetNode.ButtonVariant) -> MainButtonStyle {
        switch variant {
        case .primary:
            MainButtonStyle(
                backgroundColor: Color(.textAndIconsPrimaryDark),
                foregroundColor: Color(.textAndIconsPrimaryLight),
                height: 44
            )
        case .secondary:
            MainButtonStyle(
                backgroundColor: .bgActionTertiary,
                foregroundColor: .fgPrimary,
                height: 44
            )
        case .text:
            MainButtonStyle(
                backgroundColor: .clear,
                foregroundColor: Color(.textAndIconsPrimaryDark),
                height: 44
            )
        }
    }
}

// MARK: - TextField

private struct NodeTextFieldView: View {
    let props: CustomMessageWidgetNode.TextFieldProps
    let modifiers: CustomMessageWidgetNode.Modifiers
    @Environment(\.widgetActionHandler) private var actionHandler
    @Environment(\.widgetPictureBoard) private var pictureBoard
    @State private var text: String

    init(props: CustomMessageWidgetNode.TextFieldProps, modifiers: CustomMessageWidgetNode.Modifiers) {
        self.props = props
        self.modifiers = modifiers
        _text = State(initialValue: props.text)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            if let label = props.label {
                Text(label)
                    .typography(.paragraphSmall)
                    .foregroundStyle(Color(.textAndIconsSecondary))
            }

            TextField(
                props.placeholder ?? "",
                text: $text
            )
            .disabled(!props.isEnabled)
            .onChange(of: text) { _, newValue in
                if let actionId = props.valueChangeAction {
                    actionHandler?(actionId, Data(newValue.utf8))
                }
                pictureBoard?.requestNewBase()
            }
        }
        .applyWidgetNodeModifiers(modifiers)
    }
}
