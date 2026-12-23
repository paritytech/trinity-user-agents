import Foundation
import FoundationExt
import GPURendering
import Observation
import os
import StructuredConcurrency
import StructuredConcurrencyTestSupport
import Testing
import TrUAPIHost
import UIKit
@testable import Materials

/// A face starts one core resolution per tree, reports a node it draws Plain for an app reason once per resolution,
/// and keeps a node's renderer while its layers stay the same.
@Suite("Materials face lifecycle", .timeLimit(.minutes(2)))
@MainActor
struct MaterialsFaceTests {
    @Test func aNewTreeStartsItsResolutionBeforeTheOldOneIsCancelled() throws {
        let harness = try makeHarness()

        harness.face.show(.string(text: "first"))
        harness.face.show(.string(text: "second"))

        #expect(harness.resolver.events == [.started(0), .started(1), .cancelled(0)])
    }

    @Test func showingTheFollowedTreeAgainStartsNoResolution() throws {
        let harness = try makeHarness()

        harness.face.show(.string(text: "face"))
        harness.face.show(.string(text: "face"))
        #expect(harness.resolver.events == [.started(0)])

        harness.face.show(.string(text: "other"))
        #expect(harness.resolver.events == [.started(0), .started(1), .cancelled(0)])
    }

    @Test func aNodePlainForAnAppReasonIsReportedOncePerResolution() async throws {
        let harness = try makeHarness()
        let failing = drawing([layerWithMissingImage()], noiseSeed: 0)
        let expected = StubMaterialsResolution.Report(node: 0, material: material(1), reason: .notFound)
        harness.face.show(.string(text: "face"))
        let first = try harness.resolution(at: 0)

        first.push(failing)
        #expect(try await withTimeout(.hangGuard) { await first.nextReport() } == expected)

        try await awaitChange(of: { harness.face.materials }) {
            first.push(failing)
            first.push(withPlainNodeAppended(failing))
        }
        #expect(first.reports == [expected])

        harness.face.show(.string(text: "face again"))
        let second = try harness.resolution(at: 1)
        second.push(failing)
        #expect(try await withTimeout(.hangGuard) { await second.nextReport() } == expected)
        #expect(first.reports == [expected])
    }

    @Test func aRendererIsKeptWhileItsLayersAreUnchangedAndReplacedWhenTheyChange() async throws {
        let harness = try makeHarness()
        harness.face.show(.string(text: "face"))
        let resolution = try harness.resolution(at: 0)
        let original = try drawnLayer(material: 1)

        try await awaitChange(of: { harness.face.materials }) { resolution.push(drawing([original])) }
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
        let drawn = try #require(harness.face.renderer(at: 0, childrenSettled: true))
        #expect(harness.noiseSeeds.withLock { $0 } == [7])

        try await awaitChange(of: { harness.face.materials }) {
            resolution.push(drawing([original]))
            resolution.push(withPlainNodeAppended(drawing([original])))
        }
        #expect(harness.face.renderer(at: 0, childrenSettled: true) === drawn)

        let changed = try drawnLayer(material: 2)
        try await awaitChange(of: { harness.face.materials }) { resolution.push(drawing([changed])) }
        #expect(harness.face.renderer(at: 0, childrenSettled: true) !== drawn)
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
        let redrawn = try #require(harness.face.renderer(at: 0, childrenSettled: true))
        #expect(redrawn !== drawn)
    }

    /// `Elapsed` restarts with each new tree, so a renderer a new tree keeps starts its clock again at its next
    /// frame. A repeat of the same tree's resolution keeps the clock.
    @Test func aRendererANewTreeKeepsStartsElapsedAgain() async throws {
        let harness = try makeHarness()
        harness.face.show(.string(text: "face"))
        let first = try harness.resolution(at: 0)
        let drawn = try drawnLayer(material: 1)
        try await awaitChange(of: { harness.face.materials }) { first.push(drawing([drawn])) }
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
        let renderer = try #require(harness.face.renderer(at: 0, childrenSettled: true))
        _ = renderer.elapsed(at: 5)
        try await awaitChange(of: { harness.face.materials }) {
            first.push(withPlainNodeAppended(drawing([drawn])))
        }
        let originAfterRepeat = renderer.elapsedOrigin

        harness.face.show(.string(text: "next tree"))
        let second = try harness.resolution(at: 1)
        try await awaitChange(of: { harness.face.materials }) { second.push(drawing([drawn])) }

        #expect(harness.face.renderer(at: 0, childrenSettled: true) === renderer)
        #expect([originAfterRepeat, renderer.elapsedOrigin] == [5, nil])
    }

    @Test func aNodeOverBudgetIsReportedLimitExceededOnceAndStaysPlain() async throws {
        let harness = try makeHarness()
        harness.face.show(.string(text: "face"))
        let resolution = try harness.resolution(at: 0)
        let drawn = try drawnLayer(material: 1)
        try await awaitChange(of: { harness.face.materials }) { resolution.push(drawing([drawn])) }
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }

        harness.face.fallBackOverBudget(at: 0)
        harness.face.fallBackOverBudget(at: 0)

        #expect(resolution.reports == [StubMaterialsResolution.Report(node: 0, material: nil, reason: .limitExceeded)])
        #expect(harness.face.renderer(at: 0, childrenSettled: true) == nil)
    }

    /// A chat keeps the face of every message, so one off screen must hold no pixels. `Elapsed` counts on meanwhile.
    @Test func aFaceHoldsARendererOnlyWhileItsPixelsAreHeld() async throws {
        let harness = try makeHarness(holdingPixels: false)
        harness.face.show(.string(text: "face"))
        let resolution = try harness.resolution(at: 0)
        let drawn = try drawnLayer(material: 1)
        try await awaitChange(of: { harness.face.materials }) { resolution.push(drawing([drawn])) }
        #expect(harness.noiseSeeds.withLock { $0 }.isEmpty)

        var holds = [harness.face.holdPixels(), harness.face.holdPixels()]
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
        weak var released = harness.face.renderer(at: 0, childrenSettled: true)
        _ = released?.elapsed(at: 5)
        holds.removeLast()
        #expect(released != nil)
        holds.removeLast()
        #expect(released == nil)

        holds.append(harness.face.holdPixels())
        try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
        #expect(harness.face.renderer(at: 0, childrenSettled: true)?.elapsedOrigin == 5)
        #expect(resolution.reports.isEmpty)
    }

    /// Each face holds a 2x2 Base of 16 bytes and a noise texture of 1 byte.
    @Test func theFacesThatLeftTheScreenLastKeepTheirPixelsWithinTheByteBudget() async throws {
        let recentPixels = MaterialsRecentPixels(byteBudget: 40, center: NotificationCenter())
        let session = recentPixels.openSession()
        let faces = try await [makeDrawnFace(), makeDrawnFace(), makeDrawnFace()]

        let replaced = leaveScreen(faces[0].face, recentPixels)
        let leastRecent = leaveScreen(faces[1].face, recentPixels)
        let kept = [leaveScreen(faces[0].face, recentPixels), leaveScreen(faces[2].face, recentPixels)]

        withExtendedLifetime((session, faces)) {
            #expect(replaced.value == nil)
            #expect(leastRecent.value == nil)
            #expect(kept.allSatisfy { $0.value != nil })
        }
    }

    @Test func aNoiseTextureTwoFacesShareCountsOnce() async throws {
        let recentPixels = MaterialsRecentPixels(byteBudget: 33, center: NotificationCenter())
        let session = recentPixels.openSession()
        let noiseCache = try makeNoiseCache()
        let faces = try await [
            makeDrawnFace(noiseCache: noiseCache),
            makeDrawnFace(noiseCache: noiseCache)
        ]

        let holds = faces.map { leaveScreen($0.face, recentPixels) }

        withExtendedLifetime((session, faces)) {
            #expect(holds.allSatisfy { $0.value != nil })
        }
    }

    @Test func aFaceLargerThanTheBudgetLeavesTheOthersKept() async throws {
        let recentPixels = MaterialsRecentPixels(byteBudget: 40, center: NotificationCenter())
        let session = recentPixels.openSession()
        let faces = try await [makeDrawnFace(), makeDrawnFace(baseSide: 4)]

        let small = leaveScreen(faces[0].face, recentPixels)
        let large = leaveScreen(faces[1].face, recentPixels)

        withExtendedLifetime((session, faces)) {
            #expect(small.value != nil)
            #expect(large.value == nil)
        }
    }

    /// A closed chat's cells can leave the window after the chat itself, so a late one must not be kept either.
    @Test func closingTheLastSessionFreesThePixelsAndKeepsNoLateFace() throws {
        let recentPixels = MaterialsRecentPixels(byteBudget: 40, center: NotificationCenter())
        let faces = try (0 ..< 2).map { _ in try makeHarness(holdingPixels: false).face }
        var sessions = [recentPixels.openSession(), recentPixels.openSession()]
        let kept = leaveScreen(faces[0], recentPixels)

        sessions.removeLast()
        #expect(kept.value != nil)
        sessions.removeLast()
        #expect(kept.value == nil)

        #expect(leaveScreen(faces[1], recentPixels).value == nil)
    }

    @Test(arguments: [
        UIApplication.didReceiveMemoryWarningNotification,
        UIApplication.didEnterBackgroundNotification
    ])
    func pixelsOffScreenAreFreedWhenTheSystemNeedsMemory(notification: Notification.Name) throws {
        let center = NotificationCenter()
        let recentPixels = MaterialsRecentPixels(byteBudget: 40, center: center)
        let session = recentPixels.openSession()
        let face = try makeHarness(holdingPixels: false).face
        let kept = leaveScreen(face, recentPixels)
        #expect(kept.value != nil)

        center.post(name: notification, object: nil)

        withExtendedLifetime(session) {
            #expect(kept.value == nil)
        }
    }

    @Test func aFaceOfLoadingAndPlainNodesMakesNoRendererAndAsksForNoNoise() async throws {
        let harness = try makeHarness()
        harness.face.show(.string(text: "face"))
        let resolution = try harness.resolution(at: 0)
        let nodes = ResolvedMaterials(nodes: [.loading, .plain(reason: .unsupported)], noiseSeed: 7)

        try await awaitChange(of: { harness.face.materials }) { resolution.push(nodes) }

        #expect(harness.face.renderer(at: 0, childrenSettled: true) == nil)
        #expect(harness.face.renderer(at: 1, childrenSettled: true) == nil)
        #expect(harness.noiseSeeds.withLock { $0 }.isEmpty)
        #expect(resolution.reports.isEmpty)
    }
}

private struct Harness {
    let face: MaterialsFace
    let resolver: StubMaterialsResolver
    let noiseSeeds: OSAllocatedUnfairLock<[UInt32]>
    let pixels: MaterialsPixelHold?
}

private extension Harness {
    /// Fails the test, rather than trapping, when the face has not started that many resolutions.
    func resolution(at index: Int) throws -> StubMaterialsResolution {
        let resolutions = resolver.resolutions
        return try #require(resolutions.indices.contains(index) ? resolutions[index] : nil)
    }
}

@MainActor
private func leaveScreen(
    _ face: MaterialsFace,
    _ recentPixels: MaterialsRecentPixels
) -> WeakBox<MaterialsPixelHold> {
    let hold = face.holdPixels()
    recentPixels.keep(hold)
    return WeakBox(hold)
}

private func makeNoiseCache() throws -> MaterialNoiseCache {
    let gpu = try #require(GPUContext.shared)
    return MaterialNoiseCache(
        generate: { _ in Data([0]) },
        upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
    )
}

/// A face whose one node has its Base. The harness holds its pixels, so its textures stay whatever is kept. A test must
/// keep the harness alive to its end, because an optimized build frees it after its last use.
@MainActor
private func makeDrawnFace(baseSide: Int = 2, noiseCache: MaterialNoiseCache? = nil) async throws -> Harness {
    let harness = try makeHarness(noiseCache: noiseCache)
    harness.face.show(.string(text: "face"))
    let resolution = try harness.resolution(at: 0)
    let drawn = try drawnLayer(material: 1)
    try await awaitChange(of: { harness.face.materials }) { resolution.push(drawing([drawn])) }
    try await awaitUntil { harness.face.renderer(at: 0, childrenSettled: true) != nil }
    let renderer = try #require(harness.face.renderer(at: 0, childrenSettled: true))
    try renderer.setBase(width: baseSide, height: baseSide) { _ in }
    return harness
}

@MainActor
private func makeHarness(holdingPixels: Bool = true, noiseCache: MaterialNoiseCache? = nil) throws -> Harness {
    let gpu = try #require(GPUContext.shared)
    let noiseSeeds = OSAllocatedUnfairLock(initialState: [UInt32]())
    let noiseCache = try noiseCache ?? MaterialNoiseCache(
        generate: { seed in
            noiseSeeds.withLock { $0.append(seed) }
            return Data([0])
        },
        upload: { bytes in try gpu.texture(r8: bytes, width: 1, height: 1) }
    )
    let resolver = StubMaterialsResolver()
    let face = MaterialsFace(
        context: .pocketCard(cardId: "card"),
        resolver: resolver,
        gpuContext: gpu,
        imageLoader: StubMaterialImageLoader(),
        textureCache: MaterialTextureCache(),
        noiseCache: noiseCache,
        logger: SilentLogger(),
        baseScheduler: .shared
    )
    return Harness(
        face: face,
        resolver: resolver,
        noiseSeeds: noiseSeeds,
        pixels: holdingPixels ? face.holdPixels() : nil
    )
}

/// Runs `action`, then returns once `read` observes a change. Observation starts before `action` runs, so the change
/// the action causes cannot be missed. Observation skips a set equal to the current value, so `action` must make a
/// change.
@MainActor
private func awaitChange(
    of read: @escaping @Sendable @MainActor () -> some Any,
    after action: @escaping @Sendable @MainActor () -> Void
) async throws {
    let (changes, signal) = AsyncStream.makeStream(of: Void.self)
    withObservationTracking { _ = read() } onChange: { signal.yield() }
    action()
    try await withTimeout(.hangGuard) {
        for await _ in changes {
            return
        }
        throw CancellationError()
    }
}

/// `materials` with one more Plain node. Observation skips a set equal to the current value, so a repeat of the
/// current materials is followed by this copy, which is the change a wait observes. The face applies pushes in order.
private func withPlainNodeAppended(_ materials: ResolvedMaterials) -> ResolvedMaterials {
    ResolvedMaterials(nodes: materials.nodes + [.plain(reason: .unsupported)], noiseSeed: materials.noiseSeed)
}

private func drawing(_ layers: [ReadyLayer], noiseSeed: UInt32 = 7) -> ResolvedMaterials {
    ResolvedMaterials(nodes: [.ready(layers: layers)], noiseSeed: noiseSeed)
}

private func material(_ byte: UInt8) -> Bytes32 {
    Data(repeating: byte, count: 32)
}

/// An image argument that never loads, so the node is reported `notFound` before any shader compiles.
private func layerWithMissingImage() -> ReadyLayer {
    ReadyLayer(
        material: material(1),
        shader: MaterialShader(
            vertex: "",
            fragment: "",
            uniforms: [],
            vertexBlockSize: 0,
            fragmentBlockSize: 0,
            textures: [],
            readsTime: false,
            readsMotion: false
        ),
        args: [.samplerFloat(.source(.archive("mask.png")))]
    )
}

/// A layer the GPU compiles, from the orientation Material's shaders.
private func drawnLayer(material byte: UInt8) throws -> ReadyLayer {
    try OrientationLayerFixture.layer(material: byte, fragment: OrientationLayerFixture.source("orientation.fragment"))
}
