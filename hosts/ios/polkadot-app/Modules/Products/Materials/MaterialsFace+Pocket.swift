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
                    childrenRevision: childrenState.revision,
                    childrenSettled: childrenState.isSettled,
                    childrenLoading: childrenState.isLoading,
                    face: self
                )
            )
        }
    }
}
