import FoundationExt
import GPURendering
import IssueMonitoring
import Materials
import PolkadotUI
import SDKLogger
import SwiftUI
import TrUAPIHost

/// Builds the Materials face of a Pocket card from the dependencies the Pocket was given.
struct PocketMaterialsFaceFactory {
    let runtimeProvider: any TrUAPIHostRuntimeProviding
    let gpuContext: GPUContextProtocol
    let noiseCache: MaterialNoiseCache
    let logger: SDKLoggerProtocol
    let recorder: any HostEventRecording

    /// Nil where the device cannot draw Materials, which leaves every Materials node Plain.
    static func make(runtimeProvider: any TrUAPIHostRuntimeProviding) -> PocketMaterialsFaceFactory? {
        guard let gpuContext = GPUContext.shared,
              let noiseCache = MaterialNoiseCache.shared
        else { return nil }
        return PocketMaterialsFaceFactory(
            runtimeProvider: runtimeProvider,
            gpuContext: gpuContext,
            noiseCache: noiseCache,
            logger: Logger.shared,
            recorder: IssueMonitoringFactory.createHostEventRecorder()
        )
    }

    @MainActor
    func face(cardId: String, images: ProductImageResolver?, privileged: Bool) -> MaterialsFace {
        MaterialsFace(
            context: .pocketCard(cardId: cardId),
            resolver: CoreMaterialsResolver(runtimeProvider: runtimeProvider),
            gpuContext: gpuContext,
            imageLoader: PocketMaterialImageLoader(
                runtimeProvider: runtimeProvider,
                images: images,
                privileged: privileged
            ),
            noiseCache: noiseCache,
            logger: logger,
            recorder: recorder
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

/// The Materials face of each Pocket card on display, shared by every view that draws the card, so opening a card
/// reuses the face its Pocket row already resolved. A face lives only while a view holds it.
@MainActor
final class PocketMaterialsFaceCache {
    private var faces: [PocketCardKey: WeakBox<MaterialsFace>] = [:]

    func face(for key: PocketCardKey, make: () -> MaterialsFace?) -> MaterialsFace? {
        if let face = faces[key]?.value { return face }
        let made = make()
        faces = faces.filter { $0.value.value != nil }
        faces[key] = made.map(WeakBox.init)
        return made
    }
}
