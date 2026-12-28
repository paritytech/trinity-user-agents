import GPURendering
import IssueMonitoring
import Materials
import PolkadotUI
import SDKLogger
import SwiftUI
import TrUAPIHost

/// Builds the Materials face of a product-rendered body.
struct MaterialsFaceFactory {
    let runtimeProvider: any TrUAPIHostRuntimeProviding
    let gpuContext: GPUContextProtocol
    let textureCache: MaterialTextureCache
    let noiseCache: MaterialNoiseCache
    let logger: SDKLoggerProtocol
    let recorder: any HostEventRecording

    /// Nil where the device cannot draw Materials, which leaves every Materials node Plain.
    static func make(runtimeProvider: any TrUAPIHostRuntimeProviding) -> MaterialsFaceFactory? {
        guard let gpuContext = GPUContext.shared,
              let noiseCache = MaterialNoiseCache.shared
        else { return nil }
        return MaterialsFaceFactory(
            runtimeProvider: runtimeProvider,
            gpuContext: gpuContext,
            textureCache: .shared,
            noiseCache: noiseCache,
            logger: Logger.shared,
            recorder: IssueMonitoringFactory.createHostEventRecorder()
        )
    }

    @MainActor
    func face(
        context: RenderContext,
        images: ProductImageResolver?,
        bundledImage: (@Sendable (String) -> URL?)? = nil
    ) -> MaterialsFace {
        MaterialsFace(
            context: context,
            resolver: CoreMaterialsResolver(runtimeProvider: runtimeProvider),
            gpuContext: gpuContext,
            imageLoader: ProductMaterialImageLoader(
                runtimeProvider: runtimeProvider,
                images: images,
                bundledImage: bundledImage
            ),
            textureCache: textureCache,
            noiseCache: noiseCache,
            logger: logger,
            recorder: recorder,
            baseScheduler: .shared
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
