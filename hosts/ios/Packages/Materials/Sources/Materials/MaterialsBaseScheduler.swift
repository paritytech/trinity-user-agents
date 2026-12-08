import Foundation
import UIKit

/// Takes the Base of every Materials node on display frames, so the Bases of many nodes share the main thread instead
/// of stacking into one stall. One Base costs about 10 ms of main thread on an iPhone 12. Visible nodes go first.
@MainActor
public final class MaterialsBaseScheduler {
    @MainActor public static let shared = MaterialsBaseScheduler()

    private struct Request {
        weak var node: AnyObject?
        var isVisible: Bool
        var take: @MainActor () -> Void
    }

    private let frameLimit: Duration
    private let frameSource: MaterialsBaseFrameSource
    private let now: @MainActor () -> Duration
    private var requests: [Request] = []

    init(
        frameLimit: Duration = .milliseconds(4),
        frameSource: MaterialsBaseFrameSource? = nil,
        now: @escaping @MainActor () -> Duration = { ContinuousClock.now - materialsBaseClockStart }
    ) {
        let source = frameSource ?? MaterialsDisplayLink()
        self.frameLimit = frameLimit
        self.frameSource = source
        self.now = now
        source.onFrame = { [weak self] in self?.runFrame() }
    }

    /// Queues `take` for `node`. A node that is already queued keeps its place and takes the new closure.
    func request(node: AnyObject, isVisible: Bool, take: @escaping @MainActor () -> Void) {
        if let index = index(of: node) {
            requests[index].isVisible = isVisible
            requests[index].take = take
        } else {
            requests.append(Request(node: node, isVisible: isVisible, take: take))
        }
        updateFrameSource()
    }

    func cancel(node: AnyObject) {
        requests.removeAll { $0.node === node }
        updateFrameSource()
    }

    /// Changes the visibility of a queued request. It never queues one.
    func setVisible(node: AnyObject, isVisible: Bool) {
        guard let index = index(of: node) else { return }
        requests[index].isVisible = isVisible
        updateFrameSource()
    }
}

private extension MaterialsBaseScheduler {
    func index(of node: AnyObject) -> Int? {
        requests.firstIndex { $0.node === node }
    }

    /// Runs the visible requests queued at the start of the frame, in arrival order. The first always runs; each
    /// further one waits while the frame has spent `frameLimit`. Requests whose node is gone are dropped.
    func runFrame() {
        requests.removeAll { $0.node == nil }
        let frameStart = now()
        let waiting = requests.filter(\.isVisible).compactMap(\.node)
        var startedAny = false
        for node in waiting {
            if startedAny, now() - frameStart >= frameLimit { break }
            guard let index = index(of: node), requests[index].isVisible else { continue }
            let take = requests.remove(at: index).take
            take()
            startedAny = true
        }
        updateFrameSource()
    }

    func updateFrameSource() {
        frameSource.isRunning = requests.contains { $0.isVisible }
    }
}

private let materialsBaseClockStart = ContinuousClock.now

/// The display frames the scheduler takes Bases on. Production uses a display link; tests inject a fake.
@MainActor
protocol MaterialsBaseFrameSource: AnyObject {
    /// Called once per display frame, after Core Animation commits, while running.
    var onFrame: (@MainActor () -> Void)? { get set }
    var isRunning: Bool { get set }
}

/// A display link that is created on first run and paused, not removed, between runs. Invalidated with its owner.
@MainActor
private final class MaterialsDisplayLink: MaterialsBaseFrameSource {
    var onFrame: (@MainActor () -> Void)?
    private var link: CADisplayLink?

    isolated deinit {
        link?.invalidate()
    }

    var isRunning: Bool {
        get { link.map { !$0.isPaused } ?? false }
        set {
            if newValue {
                displayLink().isPaused = false
            } else {
                link?.isPaused = true
            }
        }
    }

    private func displayLink() -> CADisplayLink {
        if let link { return link }
        let created = CADisplayLink(
            target: MaterialsDisplayLinkTarget(owner: self),
            selector: #selector(MaterialsDisplayLinkTarget.fire(_:))
        )
        created.add(to: .main, forMode: .common)
        link = created
        return created
    }
}

/// The display link retains its target, so the target holds its owner weakly.
@MainActor
private final class MaterialsDisplayLinkTarget: NSObject {
    private weak var owner: MaterialsDisplayLink?

    init(owner: MaterialsDisplayLink) {
        self.owner = owner
    }

    @objc func fire(_: CADisplayLink) {
        owner?.onFrame?()
    }
}
