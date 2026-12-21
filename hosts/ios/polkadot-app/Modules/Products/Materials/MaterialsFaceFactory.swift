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
    let noiseCache: MaterialNoiseCache
    let logger: SDKLoggerProtocol
    let recorder: any HostEventRecording

    /// False where the device has no GPU context, so no face is made and `Touch` nodes never take the finger.
    static var canDrawFaces: Bool {
        GPUContext.shared != nil
    }

    /// Nil where the device cannot draw Materials, which leaves every Materials node Plain.
    static func make(runtimeProvider: any TrUAPIHostRuntimeProviding) -> MaterialsFaceFactory? {
        guard let gpuContext = GPUContext.shared,
              let noiseCache = MaterialNoiseCache.shared
        else { return nil }
        return MaterialsFaceFactory(
            runtimeProvider: runtimeProvider,
            gpuContext: gpuContext,
            noiseCache: noiseCache,
            logger: Logger.shared,
            recorder: IssueMonitoringFactory.createHostEventRecorder()
        )
    }

    /// Resolves through the shared runtime unless `resolver` says otherwise. With `materials_enabled` off, `Touch`
    /// nodes take no finger.
    @MainActor
    func face(
        context: RenderContext,
        images: ProductImageResolver?,
        bundledImage: (@Sendable (String) -> URL?)? = nil,
        resolver: (any MaterialsResolving)? = nil
    ) -> MaterialsFace {
        MaterialsFace(
            context: context,
            resolver: resolver ?? CoreMaterialsResolver(runtimeProvider: runtimeProvider),
            gpuContext: gpuContext,
            imageLoader: ProductMaterialImageLoader(
                runtimeProvider: runtimeProvider,
                images: images,
                bundledImage: bundledImage
            ),
            noiseCache: noiseCache,
            logger: logger,
            recorder: recorder,
            baseScheduler: .shared,
            takesTouch: runtimeProvider.materialsEnabled
        )
    }
}

extension MaterialsFace {
    /// Draws this face's Materials nodes for the widget view.
    var drawer: WidgetMaterialsDrawer {
        WidgetMaterialsDrawer { [weak self] index, bleed, children, childrenState in
            guard let self else { return children }
            return AnyView(
                MaterialsNodeView(
                    index: index,
                    bleed: bleed,
                    liftSurface: { node, surface in
                        AnyView(node.widgetLiftedSurface(index: index, bleed: bleed, surface: surface))
                    },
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

extension MaterialsFace {
    /// Hands the widget view the state of each Touch node this face reads.
    var touchAreas: WidgetTouchAreas {
        WidgetTouchAreas(
            lookUp: { [weak self] index, size in
                self?.touchArea(at: Int(index), size: size).map(WidgetTouchTracker.init)
            },
            make: { [weak self] index, size in
                self?.makeTouchArea(at: Int(index), size: size).map(WidgetTouchTracker.init)
            }
        )
    }
}

/// A Touch node's state as the widget view's gesture overlay drives it.
private final class WidgetTouchTracker: WidgetTouchTracking {
    private let area: MaterialsTouchArea

    init(area: MaterialsTouchArea) {
        self.area = area
    }

    var accessibilityActions: [WidgetTouchAction] {
        area.offeredTriggers.map { WidgetTouchAction(id: $0.trigger, name: $0.action) }
    }

    func touch(_ phase: WidgetTouchPhase, at point: CGPoint, time: TimeInterval) -> [String] {
        area.sample(phase.corePhase, at: point, time: time)
    }

    func activate(_ action: WidgetTouchAction, time: TimeInterval) -> [String] {
        area.activate(trigger: action.id, time: time)
    }
}

private extension WidgetTouchPhase {
    var corePhase: TouchPhase {
        switch self {
        case .down: .down
        case .move: .move
        case .up: .up
        case .cancel: .cancel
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
