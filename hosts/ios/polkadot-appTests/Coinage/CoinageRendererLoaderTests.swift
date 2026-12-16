import Foundation
import Metal
import Testing

@testable import polkadot_app

/// Holders of the renderer share one instance, and it is freed when the last of them lets go. The
/// loader keeps no reference of its own, so these check the sharing while someone holds it and the
/// freeing once nobody does.
@Suite("Coin renderer loader", .serialized)
struct CoinageRendererLoaderTests {
    /// The shared one, deliberately: these check that everyone who holds a renderer from it gets
    /// the same instance, which a fresh instance per test could not show.
    private var loader: CoinageRendererLoader { .shared }

    @Test("Asking for the renderer does not make the caller wait for it")
    func loadingDoesNotBlockTheCaller() async {
        // How long `load` itself takes to come back, clocked inside the closure that calls it.
        // Two earlier versions of this test measured the wrong thing: one set a flag on the line
        // after `load` returned, which is true however long it blocked, and one timed the whole
        // `await`, which necessarily includes building the renderer — 23 seconds of it on CI.
        nonisolated(unsafe) var returned: TimeInterval?

        let start = CFAbsoluteTimeGetCurrent()
        let renderer: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
            loader.load { continuation.resume(returning: $0) }
            returned = CFAbsoluteTimeGetCurrent() - start
        }

        #expect(renderer != nil)
        // Enqueuing is all `load` does, so its own return is immediate however slow the machine is
        // and however long the build that follows takes.
        #expect((returned ?? .infinity) < 1)
    }

    @Test("Everyone gets the same renderer rather than another copy of it")
    func theRendererIsSharedAcrossCallers() async {
        let first: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
            loader.load { continuation.resume(returning: $0) }
        }
        let second: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
            loader.load { continuation.resume(returning: $0) }
        }

        #expect(first != nil)
        #expect(first === second)
    }

    @Test("Callers waiting together are all answered")
    func everyWaiterIsAnswered() async {
        let delivered = await withTaskGroup(of: Bool.self) { group in
            for _ in 0 ..< 8 {
                group.addTask {
                    await withCheckedContinuation { continuation in
                        loader.load { continuation.resume(returning: $0 != nil) }
                    }
                }
            }

            return await group.reduce(into: 0) { $0 += $1 ? 1 : 0 }
        }

        #expect(delivered == 8)
    }

    @Test("The view is told the samples the pipeline will be built for, before there is one")
    func sampleCountAgreesWithTheRenderer() async throws {
        let device = try #require(MTLCreateSystemDefaultDevice())
        let renderer: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
            loader.load { continuation.resume(returning: $0) }
        }

        // A view and a pipeline that disagree here fail validation at the draw call, with nothing
        // before it to say why.
        #expect(loader.sampleCount(for: device) == renderer?.sampleCount)
    }

    @Test("A renderer nobody holds is freed, and the next caller gets a new one")
    func unheldRendererIsFreedAndRebuilt() async {
        let ownLoader = CoinageRendererLoader()
        weak var released: CoinageMetalRenderer?
        do {
            let renderer: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
                ownLoader.load { continuation.resume(returning: $0) }
            }
            released = renderer
        }

        // The delivery runs on the main queue and holds the renderer until it returns. This hop is
        // queued after it, so once it resumes the delivery has finished.
        await withCheckedContinuation { continuation in
            DispatchQueue.main.async { continuation.resume() }
        }
        #expect(released == nil)

        let rebuilt: CoinageMetalRenderer? = await withCheckedContinuation { continuation in
            ownLoader.load { continuation.resume(returning: $0) }
        }
        #expect(rebuilt != nil)
    }
}
