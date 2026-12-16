import TrUAPIHost
import UIKit
import WebKit
import WebRTC

@MainActor
final class NativeMediaCompositor: NSObject {
    private struct Picture {
        let surface: MediaSurface
        let view: UIView
        var renderer: RTCMTLVideoView?
        var track: RTCVideoTrack?
    }

    private weak var product: WKWebView?
    private let below = UIView(), above = UIView()
    private var pictures: [Picture] = []
    private var displayLink: CADisplayLink?
    private var lastFrame = CGRect.null
    private weak var lastWindow: UIWindow?
    private var lastZoom: CGFloat = 0
    private var lastDeviceScale: CGFloat = 0
    private(set) var viewport: MediaViewport?
    private var revision: UInt64 = 0
    private var layoutRevision: UInt64 = 0
    var onViewport: ((MediaViewport?) -> Void)?

    func attach(_ product: WKWebView) {
        detach()
        self.product = product
        product.isOpaque = false
        product.backgroundColor = .clear
        below.isUserInteractionEnabled = false; above.isUserInteractionEnabled = false
        below.clipsToBounds = true; above.clipsToBounds = true
        let link = CADisplayLink(target: self, selector: #selector(refreshViewport))
        link.add(to: .main, forMode: .common)
        displayLink = link
        refreshViewport()
    }

    func detach() {
        displayLink?.invalidate(); displayLink = nil
        clear(); below.removeFromSuperview(); above.removeFromSuperview()
        product = nil; lastWindow = nil; lastFrame = .null; lastZoom = 0
        revision += 1; viewport = nil; onViewport?(nil)
    }

    @objc private func refreshViewport() {
        guard let product, let parent = product.superview, let window = product.window,
              visibleInHierarchy(product), product.transform.isIdentity,
              product.bounds.width > 0, product.bounds.height > 0,
              product.scrollView.zoomScale.isFinite, product.scrollView.zoomScale > 0 else {
            if viewport != nil { clear(); viewport = nil; revision += 1; onViewport?(nil) }
            return
        }
        let frame = product.convert(product.bounds, to: parent)
        let zoom = product.scrollView.zoomScale
        let deviceScale = window.screen.scale * zoom
        let width = frame.width / zoom, height = frame.height / zoom, scale = deviceScale * 1_000
        guard width.isFinite, height.isFinite, scale.isFinite,
              width >= 1, height >= 1, scale >= 1,
              width <= CGFloat(UInt32.max), height <= CGFloat(UInt32.max), scale <= CGFloat(UInt32.max) else {
            if viewport != nil { clear(); viewport = nil; revision += 1; onViewport?(nil) }
            return
        }
        guard viewport == nil || frame != lastFrame || window !== lastWindow || zoom != lastZoom
            || deviceScale != lastDeviceScale || below.superview !== parent else { return }
        clear(); revision += 1; lastFrame = frame; lastWindow = window; lastZoom = zoom; lastDeviceScale = deviceScale
        parent.insertSubview(below, belowSubview: product); parent.insertSubview(above, aboveSubview: product)
        below.frame = frame; above.frame = frame
        viewport = MediaViewport(
            revision: revision,
            width: UInt32(width),
            height: UInt32(height),
            deviceScaleNumerator: UInt32(scale),
            deviceScaleDenominator: 1_000
        )
        onViewport?(viewport)
    }

    private func visibleInHierarchy(_ view: UIView) -> Bool {
        var ancestor: UIView? = view
        while let current = ancestor {
            if current.isHidden || current.alpha == 0 { return false }
            ancestor = current.superview
        }
        return true
    }

    func clear() {
        for picture in pictures {
            if let renderer = picture.renderer { picture.track?.remove(renderer) }
            picture.view.removeFromSuperview()
        }
        pictures.removeAll()
    }

    func resetSession() { clear(); layoutRevision = 0 }

    func removeParticipant(_ participantId: Data) {
        for index in pictures.indices.reversed() {
            guard case let .remote(id, _) = pictures[index].surface.source, id == participantId else { continue }
            let picture = pictures.remove(at: index)
            if let renderer = picture.renderer { picture.track?.remove(renderer) }
            picture.view.removeFromSuperview()
        }
    }

    func refresh(track: (MediaPictureSource) throws -> RTCVideoTrack?) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for index in pictures.indices {
            let replacement = try? track(pictures[index].surface.source)
            guard replacement !== pictures[index].track else { continue }
            if let renderer = pictures[index].renderer {
                pictures[index].track?.remove(renderer)
                renderer.removeFromSuperview()
            }
            // RTCMTLVideoView ignores renderFrame(nil). Releasing its renderer,
            // rather than sending nil, is what actually discards a stale frame.
            pictures[index].renderer = nil
            pictures[index].track = replacement
            if let replacement {
                let renderer = makeRenderer(surface: pictures[index].surface, view: pictures[index].view)
                pictures[index].renderer = renderer
                replacement.add(renderer)
            }
        }
    }

    private func makeRenderer(surface: MediaSurface, view: UIView) -> RTCMTLVideoView {
        let renderer = RTCMTLVideoView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        // Metal uses the source frame size for its drawable, not the potentially
        // huge logical layout rectangle. Bound the pre-first-frame drawable too.
        renderer.setSize(CGSize(width: 1, height: 1))
        layoutRenderer(renderer, surface: surface, view: view)
        view.addSubview(renderer)
        return renderer
    }

    private func layoutRenderer(_ renderer: RTCMTLVideoView, surface: MediaSurface, view: UIView) {
        renderer.frame = CGRect(
            x: CGFloat(surface.rect.x) * lastZoom - view.frame.minX,
            y: CGFloat(surface.rect.y) * lastZoom - view.frame.minY,
            width: CGFloat(surface.rect.width) * lastZoom,
            height: CGFloat(surface.rect.height) * lastZoom
        )
        renderer.videoContentMode = surface.fit == .cover ? .scaleAspectFill : .scaleAspectFit
        renderer.transform = surface.mirrored ? CGAffineTransform(scaleX: -1, y: 1) : .identity
    }

    func set(
        viewportRevision: UInt64,
        layoutRevision: UInt64,
        surfaces: [MediaSurface],
        track: (MediaPictureSource) throws -> RTCVideoTrack?
    ) throws {
        refreshViewport()
        if !surfaces.isEmpty { try validate(surfaces, viewportRevision: viewportRevision) }
        guard layoutRevision > self.layoutRevision else {
            throw NativeMediaFailure.domain(.staleLayout(currentRevision: self.layoutRevision))
        }
        guard !surfaces.isEmpty else {
            clear()
            self.layoutRevision = layoutRevision
            return
        }
        let entries = try surfaces.sorted(by: { ($0.depth, $0.surfaceId) < ($1.depth, $1.surfaceId) })
            .map { try (surface: $0, track: track($0.source)) }
        var replacement: [Picture] = []
        replacement.reserveCapacity(entries.count)
        // All validation precedes mutation. Keep a live renderer when only its
        // layout changes, so scrolling never waits for another decoded frame.
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for (surface, source) in entries where surface.visible {
            let target = scaled(surface.rect)
            let clip = scaled(surface.clip).intersection(target).intersection(below.bounds)
            guard !clip.isNull, !clip.isEmpty else { continue }
            let previous = pictures.first {
                $0.surface.surfaceId == surface.surfaceId && $0.track === source
            }
            let container = previous?.view ?? UIView(frame: clip)
            container.frame = clip
            container.clipsToBounds = true
            container.isUserInteractionEnabled = false
            round(container, surface: surface, target: target, clip: clip)
            let renderer = previous?.renderer ?? source.map { _ in makeRenderer(surface: surface, view: container) }
            if let renderer = previous?.renderer {
                layoutRenderer(renderer, surface: surface, view: container)
            } else if let renderer {
                source?.add(renderer)
            }
            container.tag = surface.placement == .belowProduct ? 0 : 1
            replacement.append(Picture(surface: surface, view: container, renderer: renderer, track: source))
        }
        // Layers are siblings of WKWebView, never children of its snapshot tree.
        for picture in pictures where !replacement.contains(where: { $0.view === picture.view }) {
            if let renderer = picture.renderer { picture.track?.remove(renderer) }
            picture.view.removeFromSuperview()
        }
        for picture in replacement {
            (picture.view.tag == 0 ? below : above).addSubview(picture.view)
        }
        pictures = replacement; self.layoutRevision = layoutRevision
    }
}

private extension NativeMediaCompositor {
    func validate(_ surfaces: [MediaSurface], viewportRevision: UInt64) throws {
        guard let viewport else { throw NativeMediaFailure.domain(.surfaceUnavailable) }
        guard viewportRevision == viewport.revision else {
            throw NativeMediaFailure.domain(.staleViewport(currentRevision: viewport.revision))
        }
        guard surfaces.count <= 12, Set(surfaces.map(\.surfaceId)).count == surfaces.count else {
            throw NativeMediaFailure.domain(.invalidSurface)
        }
    }

    func scaled(_ rect: MediaRect) -> CGRect {
        CGRect(
            x: CGFloat(rect.x) * lastZoom,
            y: CGFloat(rect.y) * lastZoom,
            width: CGFloat(rect.width) * lastZoom,
            height: CGFloat(rect.height) * lastZoom
        )
    }

    func round(_ container: UIView, surface: MediaSurface, target: CGRect, clip: CGRect) {
        let mask = container.layer.mask as? CAShapeLayer ?? CAShapeLayer()
        mask.frame = container.bounds
        let radius = min(CGFloat(surface.cornerRadius) * lastZoom, min(target.width, target.height) / 2)
        mask.path = UIBezierPath(
            roundedRect: target.offsetBy(dx: -clip.minX, dy: -clip.minY),
            cornerRadius: radius
        ).cgPath
        container.layer.mask = mask
    }
}
