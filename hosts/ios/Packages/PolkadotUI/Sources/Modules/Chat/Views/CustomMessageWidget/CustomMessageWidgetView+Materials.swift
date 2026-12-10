import SwiftUI
import UIKit

/// Collects the pictures the live image nodes among a Materials node's children report, keyed by source. Image nodes
/// that share a source merge to loading while any of them is loading. A source that loads again, or whose view goes
/// before its replacement comes, shows its last settled picture, so the layers keep their Base meanwhile.
@MainActor
@Observable
final class WidgetPictureBoard {
    private(set) var pictures: WidgetPictures = [:]
    private(set) var revision = 0
    private(set) var isLoading = false
    @ObservationIgnored private var reports: [UUID: WidgetPictures] = [:]
    @ObservationIgnored private var settled: WidgetPictures = [:]

    func report(_ pictures: WidgetPictures, from reporter: UUID) {
        reports[reporter] = pictures
        recompute()
    }

    func withdraw(_ reporter: UUID) {
        guard reports.removeValue(forKey: reporter) != nil else { return }
        recompute()
    }

    func keepSettled(only sources: Set<CustomMessageWidgetNode.ImageSource>) {
        settled = settled.filter { sources.contains($0.key) }
        recompute()
    }

    func requestNewBase() {
        revision += 1
    }

    func isSettled(for sources: [CustomMessageWidgetNode.ImageSource]) -> Bool {
        sources.allSatisfy { source in
            guard let picture = pictures[source] else { return false }
            return picture != .loading
        }
    }
}

private extension WidgetPictureBoard {
    func recompute() {
        let live = reports.values.reduce(into: WidgetPictures()) { merged, report in
            merged.merge(report) { earlier, later in earlier == .loading ? earlier : later }
        }
        let nowLoading = live.values.contains(.loading)
        if nowLoading != isLoading { isLoading = nowLoading }
        for (source, picture) in live where picture != .loading {
            settled[source] = picture
        }
        var shown = live
        for (source, held) in settled where (shown[source] ?? .loading) == .loading {
            shown[source] = held
        }
        if shown != pictures {
            pictures = shown
            revision += 1
        }
    }
}

extension EnvironmentValues {
    @Entry var widgetPictureBoard: WidgetPictureBoard? = nil
}

struct NodeMaterialsView: View {
    let index: Int
    let children: [CustomMessageWidgetNode]
    @Environment(\.widgetMaterialsDrawer) private var drawer
    @Environment(\.widgetImageResolver) private var resolveImage
    @Environment(\.widgetPictureBoard) private var enclosingBoard
    @State private var board = WidgetPictureBoard()
    @State private var reporter = UUID()

    var body: some View {
        if let drawer {
            // Carried on the children, so a drawer that hosts them elsewhere still reaches the board and the resolver.
            drawer(
                index,
                AnyView(
                    childrenBox
                        .environment(\.widgetImageResolver, resolveImage)
                        .environment(\.widgetMaterialsBaseNeedsUpdate) { board.requestNewBase() }
                        .environment(\.widgetPictureBoard, board)
                ),
                state: WidgetMaterialsChildren(
                    revision: board.revision,
                    isSettled: board.isSettled(for: imageSources),
                    isLoading: board.isLoading
                )
            )
            .onAppear {
                board.keepSettled(only: Set(imageSources))
                enclosingBoard?.report(board.pictures, from: reporter)
            }
            .onChange(of: imageSources) { _, sources in
                board.keepSettled(only: Set(sources))
            }
            .onChange(of: board.pictures) { _, pictures in
                enclosingBoard?.report(pictures, from: reporter)
            }
            .onDisappear {
                enclosingBoard?.withdraw(reporter)
            }
        } else {
            childrenBox
        }
    }

    private var childrenBox: some View {
        NodeBoxView(props: .init(), children: children, modifiers: .empty)
    }
}

private extension NodeMaterialsView {
    var imageSources: [CustomMessageWidgetNode.ImageSource] {
        children.flatMap(\.imageSources)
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
