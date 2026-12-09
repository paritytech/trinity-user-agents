import Foundation_iOS
import FoundationExt
import GPURendering
import Metal
import os

protocol CoinageRendererLoading: AnyObject, Sendable {
    /// What ``CoinageMetalRenderer/sampleCount(for:)`` will answer, for a view that has to be
    /// configured before there is a renderer to ask.
    func sampleCount(for device: MTLDevice?) -> Int

    /// Hands over the renderer, building it first if nobody holds one.
    ///
    /// Always answers on the main queue and never inline, so a caller has the same shape of life
    /// whether it is the first to ask or the hundredth.
    func load(_ deliver: @escaping (CoinageMetalRenderer?) -> Void)
}

/// Builds the renderer away from the main thread, and gives the same instance to everyone who
/// holds it at the same time.
///
/// The renderer owns the meshes, the studio, the relief atlas and the compiled pipeline. Every coin
/// on every screen uses the same ones. Building them takes about three hundred milliseconds of
/// assets and, on a cold build, another four hundred or so for Metal to compile the pipeline, which
/// is why callers share one rather than build their own on the main thread.
///
/// The loader keeps no reference of its own. While someone holds the renderer, every `load` answers
/// with that instance. When the last holder lets go, the renderer is freed, and the next `load`
/// builds a new one, which costs the asset load again.
///
/// Callers get the renderer when it is ready and draw nothing until then. With no holder, that is
/// a whole build of an empty strip rather than a frozen tap.
///
/// Views take ``shared`` unless a test hands them something else.
final class CoinageRendererLoader: CoinageRendererLoading, @unchecked Sendable {
    static let shared = CoinageRendererLoader()

    private enum State {
        case idle
        case loading
        case ready(WeakBox<CoinageMetalRenderer>)
        case unavailable
    }

    private let logger: LoggerProtocol
    private let context: GPUContextProtocol?
    private let state = OSAllocatedUnfairLock(initialState: State.idle)
    private let waiting = OSAllocatedUnfairLock(initialState: [(CoinageMetalRenderer?) -> Void]())

    init(logger: LoggerProtocol = Logger.shared, context: GPUContextProtocol? = GPUContext.shared) {
        self.logger = logger
        self.context = context
    }

    func sampleCount(for device: MTLDevice?) -> Int {
        CoinageMetalRenderer.sampleCount(for: device)
    }

    func load(_ deliver: @escaping (CoinageMetalRenderer?) -> Void) {
        let work: (() -> Void)? = state.withLockUnchecked { current in
            switch current {
            case let .ready(holder):
                if let renderer = holder.value {
                    return { DispatchQueue.main.async { deliver(renderer) } }
                }
            case .unavailable:
                return { DispatchQueue.main.async { deliver(nil) } }
            case .loading:
                waiting.withLockUnchecked { $0.append(deliver) }
                return nil
            case .idle:
                break
            }

            current = .loading
            waiting.withLockUnchecked { $0.append(deliver) }
            return build
        }

        work?()
    }
}

private extension CoinageRendererLoader {
    func build() {
        Task(priority: .userInitiated) { [self] in
            let renderer = await makeRenderer()

            let built: State = renderer.map { .ready(WeakBox($0)) } ?? .unavailable
            state.withLockUnchecked { $0 = built }

            let deliveries = waiting.withLockUnchecked { waiting -> [(CoinageMetalRenderer?) -> Void] in
                defer { waiting = [] }

                return waiting
            }

            DispatchQueue.main.async {
                for deliver in deliveries {
                    deliver(renderer)
                }
            }
        }
    }

    /// Nothing can be drawn without a renderer, and nothing on this screen can recover from that,
    /// so the failure is reported rather than raised: the card keeps its figures and shows no
    /// coins. Worth a line in the log, because the causes (a device without Metal, an asset that
    /// did not ship, a shader that did not compile) are all things we would want to know about.
    func makeRenderer() async -> CoinageMetalRenderer? {
        do {
            guard let context else { throw GPUContextError.noDevice }

            return try await CoinageMetalRenderer(context: context)
        } catch {
            logger.error("Coin renderer unavailable, drawing no coins: \(error)")

            return nil
        }
    }
}
