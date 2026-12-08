import GPURendering
import IssueMonitoring
import Materials
import PolkadotUI
import SwiftUI
import TrUAPIHost

extension MaterialsFace {
    /// A Pocket card's face, or nil where Materials cannot draw, which leaves every Materials node Plain.
    static func pocketCard(cardId: String, images: ProductImageResolver?, privileged: Bool) -> MaterialsFace? {
        guard let runtimeProvider: TrUAPIHostRuntimeProviding = RootDependencyLocator.getDependency(),
              let gpuContext = GPUContext.shared,
              let noiseCache = MaterialNoiseCache.shared
        else { return nil }
        return MaterialsFace(
            context: .pocketCard(cardId: cardId),
            resolver: CoreMaterialsResolver(runtimeProvider: runtimeProvider),
            gpuContext: gpuContext,
            imageLoader: PocketMaterialImageLoader(
                runtimeProvider: runtimeProvider,
                images: images,
                privileged: privileged
            ),
            noiseCache: noiseCache,
            logger: Logger.shared,
            recorder: IssueMonitoringFactory.createHostEventRecorder()
        )
    }
}

extension MaterialsFace {
    /// Draws this face's Materials nodes for the widget view.
    var drawer: WidgetMaterialsDrawer {
        WidgetMaterialsDrawer { [weak self] index, children, childrenState in
            guard let self else { return children }
            return AnyView(
                MaterialsNodeView(
                    index: index,
                    children: children,
                    childrenState: MaterialsChildrenState(
                        revision: childrenState.revision,
                        isSettled: childrenState.isSettled,
                        isLoading: childrenState.isLoading
                    ),
                    face: self
                )
            )
        }
    }
}

extension MaterialsChildrenState {
    /// Maps the widget's view of a Materials node's children onto the state the node draws from.
    init(revision: Int, isSettled: Bool, isLoading: Bool) {
        if !isSettled {
            self = .loading
        } else if isLoading {
            self = .reloading
        } else {
            self = .settled(revision: revision)
        }
    }
}
