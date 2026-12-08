import SwiftUI
import UIKit
import DesignSystem

// MARK: - Action Handler

public typealias WidgetActionHandler = (String, String?) -> Void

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
/// that changes whenever their pictures change. The children draw each image from the pictures their live copy holds,
/// so a snapshot of them shows every image as the card does.
public struct WidgetMaterialsDrawer: Sendable {
    public typealias Draw = @MainActor @Sendable (
        _ index: Int,
        _ children: AnyView,
        _ state: WidgetMaterialsChildren
    ) -> AnyView

    private let draw: Draw

    public init(_ draw: @escaping Draw) {
        self.draw = draw
    }

    @MainActor
    public func callAsFunction(_ index: Int, _ children: AnyView, state: WidgetMaterialsChildren) -> AnyView {
        draw(index, children, state)
    }
}

/// What a Materials node's children look like now. `revision` changes whenever their pictures change or a child asks
/// for a new Base, which takes a new snapshot of them. `isSettled` is true once no image among them is loading.
/// `isLoading` is true while an image among the live children is loading, including one that comes back with a source
/// it already showed; the Base waits for it.
public struct WidgetMaterialsChildren: Equatable, Sendable {
    public let revision: Int
    public let isSettled: Bool
    public let isLoading: Bool
}

/// What an image node shows for its source: nothing yet, the picture, or a failure.
private enum Picture: Equatable {
    case loading
    case loaded(UIImage)
    case unavailable
}

private typealias WidgetPictures = [CustomMessageWidgetNode.ImageSource: Picture]

/// The pictures the live image nodes among a Materials node's children publish, keyed by source.
/// Image nodes that share a source merge to loading while any of them is loading.
private struct WidgetPicturesKey: PreferenceKey {
    static let defaultValue: WidgetPictures = [:]

    static func reduce(value: inout WidgetPictures, nextValue: () -> WidgetPictures) {
        value.merge(nextValue()) { earlier, later in
            earlier == .loading ? earlier : later
        }
    }
}

extension EnvironmentValues {
    @Entry var widgetActionHandler: WidgetActionHandler? = nil
    @Entry var widgetImageResolver: WidgetImageResolver? = nil
    @Entry var widgetMaterialsDrawer: WidgetMaterialsDrawer? = nil
    /// A child calls this after a change that keeps the tree, so the enclosing Materials node takes a new Base.
    @Entry var widgetMaterialsBaseNeedsUpdate: (@MainActor () -> Void)? = nil
}

// MARK: - Public Entry Point

public struct CustomMessageWidgetView: View {
    let node: CustomMessageWidgetNode
    var onAction: WidgetActionHandler?
    var resolveImage: WidgetImageResolver?
    var materialsDrawer: WidgetMaterialsDrawer?

    /// Without a `materialsDrawer`, every Materials node draws as its children alone.
    public init(
        node: CustomMessageWidgetNode,
        onAction: WidgetActionHandler? = nil,
        resolveImage: WidgetImageResolver?,
        materialsDrawer: WidgetMaterialsDrawer? = nil
    ) {
        self.node = node
        self.onAction = onAction
        self.resolveImage = resolveImage
        self.materialsDrawer = materialsDrawer
    }

    public var body: some View {
        WidgetNodeContent(node: node)
            .environment(\.widgetActionHandler, onAction)
            .environment(\.widgetImageResolver, resolveImage)
            .environment(\.widgetMaterialsDrawer, materialsDrawer)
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
        case let .materials(index, children):
            NodeMaterialsView(index: index, children: children)
        }
    }
}

// MARK: - Materials

private struct NodeMaterialsView: View {
    let index: Int
    let children: [CustomMessageWidgetNode]
    @Environment(\.widgetMaterialsDrawer) private var drawer
    @Environment(\.widgetImageResolver) private var resolveImage
    @State private var pictures: WidgetPictures = [:]
    @State private var isLoading = false
    @State private var revision = 0

    var body: some View {
        if let drawer {
            // Carried on the children themselves, so a drawer that renders them away from this
            // hierarchy still draws their images.
            // Its children draw in a hosting view that preferences do not leave, so an enclosing Materials node
            // learns their pictures from here.
            drawer(
                index,
                AnyView(
                    childrenBox
                        .environment(\.widgetImageResolver, resolveImage)
                        .environment(\.widgetMaterialsBaseNeedsUpdate) { revision += 1 }
                        .onPreferenceChange(WidgetPicturesKey.self) { livePictures in
                            isLoading = livePictures.values.contains(.loading)
                            let updated = keepingSettledPictures(livePictures)
                            if updated != pictures { revision += 1 }
                            pictures = updated
                        }
                ),
                state: WidgetMaterialsChildren(revision: revision, isSettled: isSettled, isLoading: isLoading)
            )
            .preference(key: WidgetPicturesKey.self, value: pictures)
        } else {
            childrenBox
        }
    }

    private var childrenBox: some View {
        NodeBoxView(props: .init(), children: children, modifiers: .empty)
    }
}

private extension NodeMaterialsView {
    /// True once every image among the children has published a picture and none is loading.
    var isSettled: Bool {
        children.flatMap(\.imageSources).allSatisfy { source in
            guard let picture = pictures[source] else { return false }
            return picture != .loading
        }
    }

    /// A view that comes back with a source it already showed publishes loading again; keeping the settled picture
    /// stops its layers and its siblings dropping back to a spinner for that frame.
    func keepingSettledPictures(_ livePictures: WidgetPictures) -> WidgetPictures {
        livePictures.reduce(into: [:]) { result, entry in
            let (source, live) = entry
            if live == .loading, let held = pictures[source], held != .loading {
                result[source] = held
            } else {
                result[source] = live
            }
        }
    }
}

private extension CustomMessageWidgetNode {
    var imageSources: [ImageSource] {
        switch content {
        case let .image(props):
            [props.source]
        case let .box(_, children),
             let .column(_, children),
             let .row(_, children),
             let .materials(_, children):
            children.flatMap(\.imageSources)
        case .spacer,
             .text,
             .button,
             .textField:
            []
        }
    }
}

// MARK: - Image

private struct NodeImageView: View {
    let props: CustomMessageWidgetNode.ImageProps
    let modifiers: CustomMessageWidgetNode.Modifiers

    @Environment(\.widgetImageResolver) private var resolveImage
    @State private var picture: Picture = .loading
    /// The source `picture` was resolved for. Appearing again with it keeps the picture while it resolves again, so
    /// the card does not flash a spinner.
    @State private var resolvedSource: CustomMessageWidgetNode.ImageSource?

    var body: some View {
        content
            .applyWidgetNodeModifiers(modifiers)
            .task(id: props.source) {
                if resolvedSource != props.source { picture = .loading }
                picture = await resolveImage?(props.source).map(Picture.loaded) ?? .unavailable
                resolvedSource = props.source
            }
            .preference(key: WidgetPicturesKey.self, value: [props.source: picture])
    }

    /// Loading and failure both fill the space the node reserves, so a missing
    /// file costs the card one node rather than its layout.
    @ViewBuilder
    private var content: some View {
        switch picture {
        case .loading:
            placeholder(ProgressView())
        case let .loaded(image):
            switch (modifiers.hasOwnWidth, modifiers.hasOwnHeight) {
            case (true, true):
                props.fit.apply(to: Image(uiImage: image))
            case (false, false):
                CustomMessageWidgetNode.ImageFit.scaleDown.apply(to: Image(uiImage: image))
            case let (width, height) where props.fit == .none:
                Image(uiImage: image)
                    .frame(
                        minWidth: 0,
                        maxWidth: width ? .infinity : nil,
                        minHeight: 0,
                        maxHeight: height ? .infinity : nil
                    )
                    .clipped()
            default:
                Image(uiImage: image).resizable().aspectRatio(contentMode: .fit)
            }
        case .unavailable:
            placeholder(
                Image(.fileNotFound)
                    .resizable()
                    .scaledToFit()
                    .frame(maxWidth: 44, maxHeight: 44)
                    .foregroundStyle(Color.fgTertiary)
            )
            .accessibilityLabel(String(localized: .chatMediaNoLongerAvailable))
        }
    }

    private func placeholder(_ view: some View) -> some View {
        view.frame(
            maxWidth: modifiers.hasOwnWidth ? .infinity : nil,
            maxHeight: modifiers.hasOwnHeight ? .infinity : nil
        )
    }
}

private extension CustomMessageWidgetNode.ImageFit {
    @ViewBuilder
    func apply(to image: Image) -> some View {
        switch self {
        case .none:
            Color.clear.overlay(image).clipped()
        case .fill:
            image.resizable()
        case .cover:
            Color.clear.overlay(image.resizable().scaledToFill()).clipped()
        case .contain:
            image.resizable().aspectRatio(contentMode: .fit)
        case .scaleDown:
            ViewThatFits {
                image
                image.resizable().scaledToFit()
            }
        }
    }
}

// MARK: - Box

private struct NodeBoxView: View {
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
        Text(props.text)
            .textStyle(props.labelStyle)
            .foregroundStyle(props.color)
            .applyWidgetNodeModifiers(modifiers)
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
    @Environment(\.widgetMaterialsBaseNeedsUpdate) private var materialsBaseNeedsUpdate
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
                    actionHandler?(actionId, newValue)
                }
                materialsBaseNeedsUpdate?()
            }
        }
        .applyWidgetNodeModifiers(modifiers)
    }
}

// MARK: - Preview

#if DEBUG
    #Preview {
        ScrollView {
            CustomMessageWidgetView(
                node: .previewTransferCard,
                onAction: { actionId, payload in
                    print("Action: \(actionId), payload: \(payload ?? "nil")")
                },
                resolveImage: nil
            )
            .padding()
        }
    }

    extension CustomMessageWidgetNode {
        // swiftlint:disable function_body_length
        static var previewTransferCard: CustomMessageWidgetNode {
            let title = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Transfer DOT",
                    labelStyle: .title18SemiBold(),
                    color: Color(.textAndIconsPrimaryDark)
                ))
            )

            let subtitle = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Send tokens to another account",
                    labelStyle: .caption12Regular(),
                    color: Color(.textAndIconsSecondary)
                ))
            )

            let textField = CustomMessageWidgetNode(
                content: .textField(TextFieldProps(
                    text: "",
                    placeholder: "Enter address",
                    label: "Recipient",
                    valueChangeAction: "onAddressChange"
                )),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0),
                    fillWidth: true
                )
            )

            let primaryButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Send",
                    variant: .primary,
                    clickAction: "onSend"
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            let secondaryButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Cancel",
                    variant: .secondary,
                    clickAction: "onCancel"
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            let buttonRow = CustomMessageWidgetNode(
                content: .row(
                    RowProps(alignment: .center, arrangement: .spaceBetween),
                    children: [secondaryButton, primaryButton]
                ),
                modifiers: Modifiers(fillWidth: true)
            )

            let badge = CustomMessageWidgetNode(
                content: .text(TextProps(
                    text: "Connected",
                    labelStyle: .caption10Regular(),
                    color: Color(.textAndIconsPrimaryLight)
                )),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 4, leading: 8, bottom: 4, trailing: 8),
                    background: Background(
                        color: Color(.brandGreen),
                        shape: AnyShape(RoundedRectangle(cornerRadius: 8))
                    )
                )
            )

            let loadingButton = CustomMessageWidgetNode(
                content: .button(ButtonProps(
                    text: "Processing...",
                    variant: .primary,
                    isLoading: true
                )),
                modifiers: Modifiers(fillWidth: true)
            )

            func spacer(height: CGFloat) -> CustomMessageWidgetNode {
                CustomMessageWidgetNode(
                    content: .spacer,
                    modifiers: Modifiers(height: height)
                )
            }

            return CustomMessageWidgetNode(
                content: .column(
                    ColumnProps(alignment: .leading, arrangement: .start),
                    children: [
                        title,
                        subtitle,
                        spacer(height: 8),
                        badge,
                        spacer(height: 8),
                        textField,
                        spacer(height: 12),
                        buttonRow,
                        spacer(height: 8),
                        loadingButton
                    ]
                ),
                modifiers: Modifiers(
                    padding: EdgeInsets(top: 12, leading: 16, bottom: 12, trailing: 16),
                    background: Background(
                        color: Color(.backgroundSecondary),
                        shape: AnyShape(RoundedRectangle(cornerRadius: 16))
                    ),
                    fillWidth: true
                )
            )
        }

        // swiftlint:enable function_body_length
    }
#endif
