import UIKit
import WebKit

/// Reads the colour of the page band under the status strip from the web view's own pixels, without anything from the
/// product. It samples only when the page can have changed: a load, a navigation, a scroll of the web view, or a
/// change a script of the host's own reports from inside the page (an inner scroll, a resize, a DOM change).
@MainActor
final class StatusStripPageSampler: NSObject {
    private static let messageName = "statusStripPageChanged"
    private static let contentWorld = WKContentWorld.world(name: "StatusStripPageSampler")
    private static let sampleDelay: TimeInterval = 0.2
    private static let minimumSampleInterval: TimeInterval = 1
    private static let snapshotWidth: CGFloat = 40
    private static let minimumBandHeight: CGFloat = 44

    private static let changeScript = """
    (() => {
        if (window.__statusStripPageWatch) { return; }
        window.__statusStripPageWatch = true;
        let pending = null;
        const report = () => {
            if (pending) { return; }
            pending = setTimeout(() => {
                pending = null;
                window.webkit.messageHandlers.\(messageName)?.postMessage(0);
            }, \(Int(sampleDelay * 1_000)));
        };
        addEventListener("scroll", report, { capture: true, passive: true });
        addEventListener("resize", report);
        new MutationObserver(report).observe(document.documentElement, { subtree: true, childList: true });
        report();
    })();
    """

    private weak var webView: WKWebView?
    private let applicationState: ApplicationStateProviding
    private let onColor: (UIColor) -> Void
    private var observations: [NSKeyValueObservation] = []
    private var isSampleScheduled = false
    private var lastSampleTime: TimeInterval = 0

    init(
        webView: WKWebView,
        applicationState: ApplicationStateProviding,
        onColor: @escaping (UIColor) -> Void
    ) {
        self.webView = webView
        self.applicationState = applicationState
        self.onColor = onColor
        super.init()

        observe(webView)
        installChangeScript(in: webView)
        sample()
    }

    func stop() {
        observations = []
        webView?.configuration.userContentController.removeScriptMessageHandler(
            forName: Self.messageName,
            contentWorld: Self.contentWorld
        )
    }
}

extension StatusStripPageSampler: WKScriptMessageHandler {
    func userContentController(_: WKUserContentController, didReceive _: WKScriptMessage) {
        scheduleSample()
    }
}

private extension StatusStripPageSampler {
    func observe(_ webView: WKWebView) {
        observations = [
            webView.observe(\.isLoading) { [weak self] webView, _ in
                guard !webView.isLoading else { return }
                MainActor.assumeIsolated { self?.scheduleSample() }
            },
            webView.observe(\.url) { [weak self] _, _ in
                MainActor.assumeIsolated { self?.scheduleSample() }
            },
            webView.scrollView.observe(\.contentOffset) { [weak self] _, _ in
                MainActor.assumeIsolated { self?.scheduleSample() }
            }
        ]
    }

    func installChangeScript(in webView: WKWebView) {
        let controller = webView.configuration.userContentController
        controller.removeScriptMessageHandler(forName: Self.messageName, contentWorld: Self.contentWorld)
        controller.add(WeakScriptMessageHandler(self), contentWorld: Self.contentWorld, name: Self.messageName)

        let alreadyInstalled = controller.userScripts.contains { $0.source == Self.changeScript }
        if !alreadyInstalled {
            controller.addUserScript(WKUserScript(
                source: Self.changeScript,
                injectionTime: .atDocumentEnd,
                forMainFrameOnly: true,
                in: Self.contentWorld
            ))
        }
        webView.evaluateJavaScript(Self.changeScript, in: nil, in: Self.contentWorld)
    }

    func scheduleSample() {
        guard !isSampleScheduled else { return }

        isSampleScheduled = true
        let nextAllowedTime = lastSampleTime + Self.minimumSampleInterval
        let delay = max(Self.sampleDelay, nextAllowedTime - CACurrentMediaTime())
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            self?.isSampleScheduled = false
            self?.sampleWhenIdle()
        }
    }

    /// A snapshot blocks the main thread on the render server, so none is taken while the page scrolls or the app is
    /// not in front.
    func sampleWhenIdle() {
        guard let webView else { return }

        let scrollView = webView.scrollView
        let isScrolling = scrollView.isDragging || scrollView.isDecelerating
        guard !isScrolling, applicationState.applicationState == .active else {
            scheduleSample()
            return
        }
        sample()
    }

    func sample() {
        guard let webView, webView.window != nil, webView.bounds.width > 0 else { return }

        lastSampleTime = CACurrentMediaTime()

        let configuration = WKSnapshotConfiguration()
        configuration.rect = CGRect(
            x: 0,
            y: 0,
            width: webView.bounds.width,
            height: max(webView.safeAreaInsets.top, Self.minimumBandHeight)
        )
        configuration.snapshotWidth = NSNumber(value: Double(Self.snapshotWidth))
        configuration.afterScreenUpdates = false
        webView.takeSnapshot(with: configuration) { [weak self] image, _ in
            guard let color = image?.averageColor else { return }
            self?.onColor(color)
        }
    }
}

/// `WKUserContentController` retains its message handlers, so the sampler hands it this instead of itself.
private final class WeakScriptMessageHandler: NSObject, WKScriptMessageHandler {
    private weak var target: WKScriptMessageHandler?

    init(_ target: WKScriptMessageHandler) {
        self.target = target
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        target?.userContentController(controller, didReceive: message)
    }
}

private extension UIImage {
    var averageColor: UIColor? {
        guard let cgImage else { return nil }

        var pixel = [UInt8](repeating: 0, count: 4)
        let context = CGContext(
            data: &pixel,
            width: 1,
            height: 1,
            bitsPerComponent: 8,
            bytesPerRow: 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )
        guard let context else { return nil }

        context.interpolationQuality = .medium
        context.draw(cgImage, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return UIColor(
            red: CGFloat(pixel[0]) / 255,
            green: CGFloat(pixel[1]) / 255,
            blue: CGFloat(pixel[2]) / 255,
            alpha: 1
        )
    }
}
