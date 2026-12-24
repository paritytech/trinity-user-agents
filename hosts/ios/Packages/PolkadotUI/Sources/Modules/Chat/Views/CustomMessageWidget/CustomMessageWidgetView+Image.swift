import DesignSystem
import SwiftUI
import UIKit

struct NodeImageView: View {
    let props: CustomMessageWidgetNode.ImageProps
    let modifiers: CustomMessageWidgetNode.Modifiers

    @Environment(\.widgetImageResolver) private var resolveImage
    @Environment(\.widgetPictureBoard) private var board
    @State private var reporter = UUID()
    @State private var picture: Picture = .loading
    /// The source `picture` was resolved for. Appearing again with it keeps the picture while it resolves again, so
    /// the card does not flash a spinner.
    @State private var resolvedSource: CustomMessageWidgetNode.ImageSource?

    var body: some View {
        content
            .applyWidgetNodeModifiers(modifiers)
            .task(id: props.source) {
                if resolvedSource != props.source { picture = .loading }
                let image = await resolveImage?(props.source)
                guard !Task.isCancelled else { return }
                picture = image.map(Picture.loaded) ?? .unavailable
                resolvedSource = props.source
            }
            .onAppear { board?.report(report, from: reporter) }
            .onChange(of: report) { _, report in board?.report(report, from: reporter) }
            .onDisappear { board?.withdraw(reporter) }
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

private extension NodeImageView {
    /// The picture for the current source only. A source that has not resolved yet reports loading, so the board
    /// never holds the previous source's picture for it.
    var report: WidgetPictures {
        [props.source: resolvedSource == props.source ? picture : .loading]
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
